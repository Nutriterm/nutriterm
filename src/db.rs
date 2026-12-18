use std::path::PathBuf;

use anyhow::Result;
use chrono::{Local, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension};

use crate::food::{
    ClipboardEntry, DiaryEntry, Food, FoodPortion, MacroSummary, NutrientValue, DEFAULT_MEALS,
};
use crate::nutrition::WATER_METRIC_ID;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DayCounts {
    pub foods: usize,
    pub activities: usize,
    pub meals: usize,
}

#[derive(Debug, Clone)]
pub struct WaterChange {
    date: NaiveDate,
    removed: Vec<i64>,
    added: Option<i64>,
}

/// The rows created by one paste, scoped to the destination date.
#[derive(Debug, Clone)]
pub struct DiaryPaste {
    pub date: NaiveDate,
    pub added_meals: Vec<String>,
    entry_ids: Vec<i64>,
    original_layout: Option<MealLayout>,
}

/// Stored headings come first. Any names beyond the stored positions
/// are implicit, from the defaults or a meal with unlisted entries.
#[derive(Debug, Clone)]
struct MealLayout {
    names: Vec<String>,
    positions: Vec<i64>,
}

const CURRENT_SCHEMA_VERSION: u32 = 1;
const DIARY_FILENAME: &str = "diary.sqlite3";

// Reserve a separate range for imported items to keep them distinct
// from hand-entered foods and recipes.
pub const IMPORTED_FOOD_ID_TOP: i64 = -(1 << 40);
pub const IMPORTED_FOOD_ID_SPAN: i64 = 1 << 40;

/// Next id for a locally minted custom food or recipe: one below the
/// lowest negative id outside the CSV-import band.
pub fn next_local_food_id(conn: &Connection) -> i64 {
    let min_neg: i64 = conn
        .query_row(
            "SELECT COALESCE(MIN(id), 0) FROM foods WHERE id < 0 AND id > ?1",
            params![IMPORTED_FOOD_ID_TOP],
            |row| row.get(0),
        )
        .unwrap_or(0);
    min_neg - 1
}
// USDA nutrient IDs for the core macros
const ENERGY_KCAL: i64 = 1008;
const PROTEIN: i64 = 1003;
const TOTAL_FAT: i64 = 1004;
const CARBOHYDRATE: i64 = 1005;
const FIBER: i64 = 1079;
const SUGAR: i64 = 2000;
const SATURATED_FAT: i64 = 1258;
const SODIUM: i64 = 1093;

pub struct SearchDetails {
    pub source: Option<String>,
    pub calories_per_100g: Option<f64>,
    pub default_portion_g: Option<f64>,
    pub default_portion_label: Option<String>,
}

#[derive(Default)]
pub struct NutrientReport {
    pub entries: usize,
    pub totals: Vec<NutrientValue>,
    counts: std::collections::HashMap<i64, usize>,
}

impl NutrientReport {
    pub fn reported(&self, id: i64) -> usize {
        self.counts.get(&id).copied().unwrap_or_default()
    }

    pub fn amount(&self, id: i64) -> Option<f64> {
        self.totals
            .iter()
            .find(|v| v.nutrient_id == id)
            .map(|v| v.amount)
    }
}

pub struct Database {
    pub(crate) conn: Connection,
}

impl Database {
    pub fn resolve_data_dir(data_dir: Option<&PathBuf>) -> PathBuf {
        if let Some(d) = data_dir {
            return d.clone();
        }
        if let Ok(env_dir) = std::env::var("NUTRITERM_DATA_DIR") {
            if !env_dir.trim().is_empty() {
                return PathBuf::from(env_dir);
            }
        }
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("~/.local/share"))
            .join("nutriterm")
    }

    pub fn open(data_dir: Option<&PathBuf>) -> Result<Self> {
        let db_dir = Self::resolve_data_dir(data_dir);

        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(&db_dir)?;
        let db_path = db_dir.join(DIARY_FILENAME);
        let conn = Connection::open(&db_path)?;

        conn.execute_batch("PRAGMA journal_mode=WAL;")?;
        conn.execute_batch("PRAGMA foreign_keys=ON;")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Self::lock_down_db_perms(&db_path);

        Self::initialize(&conn)?;
        let _ = crate::activities::seed_bundled_catalog_if_empty(&conn);

        Ok(Self { conn })
    }

    /// Make a consistent snapshot including committed changes in the WAL.
    /// Requiring a new directory keeps existing backups intact.
    pub fn backup(&self, directory: &std::path::Path) -> Result<PathBuf> {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(directory).map_err(|err| {
            anyhow::anyhow!(
                "Cannot create backup directory {}: {err}",
                directory.display()
            )
        })?;
        let path = directory.canonicalize()?.join(DIARY_FILENAME);
        let file = path
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("Invalid backup path"))?;
        self.conn.execute("VACUUM INTO ?1", [file])?;
        Self::lock_down_db_perms(&path);
        let snapshot =
            Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let result: String = snapshot.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
        anyhow::ensure!(result == "ok", "Incomplete backup: {result}");
        Ok(path)
    }

    /// Open an in-memory database (for testing).
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch("PRAGMA foreign_keys=ON;")?;
        Self::initialize(&conn)?;
        let _ = crate::activities::seed_bundled_catalog_if_empty(&conn);
        Ok(Self { conn })
    }

    /// Restrict the SQLite files on Unix. An existing data directory
    /// can also contain unrelated files, so leave its permissions alone.
    fn lock_down_db_perms(_db_path: &std::path::Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for suffix in ["", "-wal", "-shm"] {
                let mut path = _db_path.as_os_str().to_owned();
                path.push(suffix);
                let path = std::path::PathBuf::from(path);
                if path.exists() {
                    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
                }
            }
        }
    }

    fn create_schema(conn: &Connection) -> Result<()> {
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS schema_version (
                version INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS nutrients (
                id            INTEGER PRIMARY KEY,
                name          TEXT NOT NULL,
                unit          TEXT NOT NULL,
                nutrient_nbr  TEXT,
                display_order INTEGER DEFAULT 999
            );

            CREATE TABLE IF NOT EXISTS food_categories (
                id   INTEGER PRIMARY KEY,
                name TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS food_sources (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                code        TEXT NOT NULL UNIQUE,
                name        TEXT NOT NULL,
                version     TEXT,
                imported_at TEXT
            );

            CREATE TABLE IF NOT EXISTS foods (
                id           INTEGER PRIMARY KEY,
                description  TEXT NOT NULL,
                category_id  INTEGER REFERENCES food_categories(id),
                brand        TEXT,
                is_custom    INTEGER DEFAULT 0,
                is_recipe    INTEGER DEFAULT 0,
                created_at   TEXT,
                source_id    INTEGER REFERENCES food_sources(id),
                source_food_id TEXT,
                updated_at   TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z',
                deleted_at   TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_foods_description ON foods(description);
            CREATE INDEX IF NOT EXISTS idx_foods_custom ON foods(is_custom);

            CREATE TABLE IF NOT EXISTS food_nutrients (
                food_id     INTEGER NOT NULL REFERENCES foods(id),
                nutrient_id INTEGER NOT NULL REFERENCES nutrients(id),
                amount      REAL NOT NULL,
                PRIMARY KEY (food_id, nutrient_id)
            );

            CREATE TABLE IF NOT EXISTS food_portions (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                food_id     INTEGER NOT NULL REFERENCES foods(id),
                amount      REAL NOT NULL,
                unit        TEXT NOT NULL,
                gram_weight REAL NOT NULL,
                description TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_food_portions_food ON food_portions(food_id);

            CREATE TABLE IF NOT EXISTS diary_entries (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                date        TEXT NOT NULL,
                meal        TEXT NOT NULL,
                food_id     INTEGER NOT NULL,
                serving_qty REAL NOT NULL DEFAULT 1.0,
                serving_unit TEXT,
                gram_weight REAL NOT NULL,
                created_at  TEXT NOT NULL,
                sort_order  INTEGER DEFAULT 0,
                updated_at  TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z',
                deleted_at  TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_diary_date_meal ON diary_entries(date, meal);

            CREATE TABLE IF NOT EXISTS recipe_ingredients (
                recipe_id   INTEGER NOT NULL REFERENCES foods(id),
                food_id     INTEGER NOT NULL REFERENCES foods(id),
                gram_weight REAL NOT NULL,
                sort_order  INTEGER DEFAULT 0,
                PRIMARY KEY (recipe_id, food_id)
            );

            CREATE TABLE IF NOT EXISTS weight_log (
                id     INTEGER PRIMARY KEY AUTOINCREMENT,
                date   TEXT NOT NULL UNIQUE,
                weight REAL NOT NULL,
                note   TEXT,
                updated_at TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z',
                deleted_at TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_weight_date ON weight_log(date);

            CREATE TABLE IF NOT EXISTS body_fat_log (
                id            INTEGER PRIMARY KEY AUTOINCREMENT,
                date          TEXT NOT NULL UNIQUE,
                body_fat_pct  REAL NOT NULL,
                note          TEXT,
                updated_at    TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z',
                deleted_at    TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_body_fat_date ON body_fat_log(date);

            CREATE TABLE IF NOT EXISTS user_profile (
                id              INTEGER PRIMARY KEY CHECK (id = 1),
                age             INTEGER,
                sex             TEXT,
                height_cm       REAL,
                weight_kg       REAL,
                activity_level  TEXT,
                calorie_target  INTEGER,
                protein_pct     INTEGER DEFAULT 30,
                carbs_pct       INTEGER DEFAULT 40,
                fat_pct         INTEGER DEFAULT 30,
                nutrition_mode  TEXT DEFAULT 'macros',
                activity_multiplier REAL,
                additional_activity_kcal REAL,
                weight_goal_kg_per_week REAL,
                tef_enabled     INTEGER DEFAULT 0,
                updated_at      TEXT,
                deleted_at      TEXT
            );

            CREATE TABLE IF NOT EXISTS meals (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                name        TEXT NOT NULL UNIQUE,
                sort_order  INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS water_log (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                date        TEXT NOT NULL,
                amount_ml   INTEGER NOT NULL,
                created_at  TEXT NOT NULL,
                updated_at  TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z',
                deleted_at  TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_water_date ON water_log(date);

            CREATE TABLE IF NOT EXISTS sleep_log (
                date        TEXT PRIMARY KEY,
                hours       REAL NOT NULL,
                updated_at  TEXT NOT NULL,
                deleted_at  TEXT
            );

            CREATE TABLE IF NOT EXISTS daily_notes (
                date        TEXT PRIMARY KEY,
                note        TEXT NOT NULL,
                updated_at  TEXT NOT NULL,
                deleted_at  TEXT
            );

            CREATE TABLE IF NOT EXISTS daily_meals (
                date        TEXT NOT NULL,
                meal_name   TEXT NOT NULL,
                sort_order  INTEGER NOT NULL DEFAULT 0,
                updated_at  TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z',
                deleted_at  TEXT,
                PRIMARY KEY (date, meal_name)
            );

            CREATE TABLE IF NOT EXISTS nutrient_targets (
                nutrient_id INTEGER PRIMARY KEY,
                rda         REAL,
                ul          REAL,
                updated_at  TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z',
                deleted_at  TEXT
            );

            CREATE TABLE IF NOT EXISTS activity_entries (
                id                  INTEGER PRIMARY KEY AUTOINCREMENT,
                date                TEXT NOT NULL,
                name                TEXT NOT NULL,
                kcal                INTEGER NOT NULL,
                included            INTEGER NOT NULL DEFAULT 1,
                sort_order          INTEGER NOT NULL DEFAULT 0,
                created_at          TEXT NOT NULL,
                updated_at          TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z',
                deleted_at          TEXT,
                activity_catalog_id INTEGER,
                duration_minutes    INTEGER
            );

            CREATE INDEX IF NOT EXISTS idx_activity_date ON activity_entries(date);

            CREATE TABLE IF NOT EXISTS activity_catalog (
                id          INTEGER PRIMARY KEY,
                name        TEXT NOT NULL UNIQUE,
                category    TEXT NOT NULL,
                met         REAL NOT NULL,
                intensity   TEXT NOT NULL,
                updated_at  TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z'
            );

            CREATE INDEX IF NOT EXISTS idx_activity_catalog_category
                ON activity_catalog(category, name);

            CREATE TABLE IF NOT EXISTS app_settings (
                key        TEXT PRIMARY KEY,
                value      TEXT NOT NULL,
                updated_at TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z',
                deleted_at TEXT
            );
            ",
        )?;
        Self::apply_import_provenance_schema(conn)?;
        Self::apply_day_template_schema(conn)?;
        Ok(())
    }
    fn apply_import_provenance_schema(conn: &Connection) -> Result<()> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS import_batches (
                id              TEXT PRIMARY KEY,
                source          TEXT NOT NULL CHECK (source IN ('cronometer', 'mfp', 'loseit')),
                mode            TEXT NOT NULL CHECK (mode IN ('skip', 'replace', 'append')),
                started_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                finished_at     TEXT,
                status          TEXT NOT NULL CHECK (status IN ('running', 'success', 'failed')),
                file_summary    TEXT NOT NULL DEFAULT '{}',
                error_message   TEXT,
                updated_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                deleted_at      TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_import_batches_started
                ON import_batches(started_at DESC);",
        )?;

        for table in [
            "diary_entries",
            "foods",
            "weight_log",
            "body_fat_log",
            "activity_entries",
            "daily_notes",
            "daily_meals",
        ] {
            for col in ["import_source", "import_batch_id", "import_external_id"] {
                if !Self::column_exists(conn, table, col) {
                    conn.execute_batch(&format!("ALTER TABLE {} ADD COLUMN {} TEXT;", table, col))?;
                }
            }
            conn.execute_batch(&format!(
                "CREATE UNIQUE INDEX IF NOT EXISTS idx_{t}_import_dedupe
                   ON {t}(import_source, import_external_id)
                   WHERE import_source IS NOT NULL;
                 CREATE INDEX IF NOT EXISTS idx_{t}_import_batch
                   ON {t}(import_batch_id)
                   WHERE import_batch_id IS NOT NULL;",
                t = table
            ))?;
        }
        Ok(())
    }
    fn column_exists(conn: &Connection, table: &str, col: &str) -> bool {
        let sql = format!("SELECT {} FROM {} LIMIT 0", col, table);
        conn.prepare(&sql).is_ok()
    }

    /// (Re)build the FTS5 full-text search index for foods.
    pub(crate) fn rebuild_fts(conn: &Connection) -> Result<()> {
        conn.execute_batch(
            "DROP TABLE IF EXISTS foods_fts;
             CREATE VIRTUAL TABLE foods_fts USING fts5(description, brand);
             INSERT INTO foods_fts(rowid, description, brand)
               SELECT id, description, COALESCE(brand, '') FROM foods
               WHERE deleted_at IS NULL;",
        )?;
        Ok(())
    }

    fn initialize(conn: &Connection) -> Result<()> {
        let tx =
            rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
        let populated: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table')",
            [],
            |row| row.get(0),
        )?;
        if populated {
            let version: u32 =
                tx.query_row("SELECT version FROM schema_version", [], |row| row.get(0))?;
            anyhow::ensure!(
                version == CURRENT_SCHEMA_VERSION,
                "Unsupported diary version {version}. Select another data directory."
            );
            crate::import::supplements::correct_dfe_labels(&tx)?;
        } else {
            Self::create_schema(&tx)?;
            tx.execute(
                "INSERT INTO schema_version (version) VALUES (?1)",
                [CURRENT_SCHEMA_VERSION],
            )?;
            Self::install_touch_triggers(&tx)?;
            tx.execute_batch("CREATE INDEX IF NOT EXISTS idx_foods_source ON foods(source_id);")?;
        }
        // Older diaries may lack the index or entries created from the CLI.
        // Limit the repair to local ids when the catalog is already indexed.
        let indexed: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name = 'foods_fts')",
            [],
            |row| row.get(0),
        )?;
        if !indexed {
            Self::rebuild_fts(&tx)?;
        } else {
            tx.execute(
                "INSERT INTO foods_fts(rowid, description, brand)
                 SELECT id, description, COALESCE(brand, '') FROM foods
                 WHERE id > ?1 AND id < 0 AND deleted_at IS NULL
                   AND NOT EXISTS (SELECT 1 FROM foods_fts WHERE rowid = foods.id)",
                [IMPORTED_FOOD_ID_TOP],
            )?;
        }
        Self::seed_default_meals(&tx)?;
        tx.commit()?;
        Ok(())
    }

    fn install_touch_triggers(conn: &Connection) -> Result<()> {
        let ts_expr = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";
        let tables: &[(&str, &str)] = &[
            ("user_profile", "id = NEW.id"),
            ("diary_entries", "id = NEW.id"),
            ("weight_log", "id = NEW.id"),
            ("body_fat_log", "id = NEW.id"),
            ("water_log", "id = NEW.id"),
            ("sleep_log", "date = NEW.date"),
            ("daily_notes", "date = NEW.date"),
            ("activity_entries", "id = NEW.id"),
            (
                "daily_meals",
                "date = NEW.date AND meal_name = NEW.meal_name",
            ),
            ("nutrient_targets", "nutrient_id = NEW.nutrient_id"),
            ("app_settings", "key = NEW.key"),
        ];

        for (table, pk_pred) in tables {
            let insert_trigger = format!(
                "DROP TRIGGER IF EXISTS {table}_touch_insert;
                 CREATE TRIGGER {table}_touch_insert
                 AFTER INSERT ON {table}
                 FOR EACH ROW
                 WHEN NEW.updated_at = '1970-01-01T00:00:00Z' OR NEW.updated_at IS NULL
                 BEGIN
                     UPDATE {table} SET updated_at = {ts_expr} WHERE {pk_pred};
                 END;",
                table = table,
                ts_expr = ts_expr,
                pk_pred = pk_pred,
            );
            conn.execute_batch(&insert_trigger)?;
            let update_trigger = format!(
                "DROP TRIGGER IF EXISTS {table}_touch_update;
                 CREATE TRIGGER {table}_touch_update
                 AFTER UPDATE ON {table}
                 FOR EACH ROW
            WHEN NEW.updated_at IS OLD.updated_at
                 BEGIN
                     UPDATE {table} SET updated_at = {ts_expr} WHERE {pk_pred};
                 END;",
                table = table,
                ts_expr = ts_expr,
                pk_pred = pk_pred,
            );
            conn.execute_batch(&update_trigger)?;
        }
        conn.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS foods_touch_insert;
             CREATE TRIGGER foods_touch_insert
             AFTER INSERT ON foods
             FOR EACH ROW
             WHEN NEW.is_custom = 1
               AND (NEW.updated_at = '1970-01-01T00:00:00Z' OR NEW.updated_at IS NULL)
             BEGIN
                 UPDATE foods SET updated_at = {ts_expr} WHERE id = NEW.id;
             END;
             DROP TRIGGER IF EXISTS foods_touch_update;
             CREATE TRIGGER foods_touch_update
             AFTER UPDATE ON foods
             FOR EACH ROW
             WHEN NEW.is_custom = 1
               AND NEW.updated_at = OLD.updated_at
             BEGIN
                 UPDATE foods SET updated_at = {ts_expr} WHERE id = NEW.id;
             END;",
            ts_expr = ts_expr,
        ))?;

        Ok(())
    }
    fn apply_day_template_schema(conn: &Connection) -> Result<()> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS day_templates (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                name        TEXT NOT NULL,
                is_default  INTEGER NOT NULL DEFAULT 0,
                created_at  TEXT NOT NULL,
                updated_at  TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z',
                deleted_at  TEXT
            );

            CREATE UNIQUE INDEX IF NOT EXISTS idx_day_templates_one_default
                ON day_templates(is_default)
                WHERE is_default = 1 AND deleted_at IS NULL;

            CREATE TABLE IF NOT EXISTS day_template_entries (
                id           INTEGER PRIMARY KEY AUTOINCREMENT,
                template_id  INTEGER NOT NULL
                                 REFERENCES day_templates(id) ON DELETE CASCADE,
                meal         TEXT NOT NULL,
                food_id      INTEGER NOT NULL,
                serving_qty  REAL NOT NULL DEFAULT 1.0,
                serving_unit TEXT,
                gram_weight  REAL NOT NULL,
                sort_order   INTEGER NOT NULL DEFAULT 0,
                updated_at   TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z',
                deleted_at  TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_day_template_entries_template
                ON day_template_entries(template_id);

            -- Which dates the default template has already been stamped
            -- onto. Without this, auto-apply would re-add the template
            -- every time the user opened a day they had deliberately
            -- emptied.
            CREATE TABLE IF NOT EXISTS day_template_applications (
                date        TEXT PRIMARY KEY,
                template_id INTEGER NOT NULL,
                applied_at  TEXT NOT NULL
            );",
        )?;
        Ok(())
    }

    fn seed_default_meals(conn: &Connection) -> Result<()> {
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM meals", [], |row| row.get(0))
            .unwrap_or(0);
        if count == 0 {
            for (i, name) in DEFAULT_MEALS.iter().enumerate() {
                conn.execute(
                    "INSERT OR IGNORE INTO meals (name, sort_order) VALUES (?1, ?2)",
                    params![name, i as i32],
                )?;
            }
        }
        Ok(())
    }

    // ── Meal Management ────────────────────────────────

    /// Get all meals ordered by sort_order.
    pub fn get_meals(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM meals ORDER BY sort_order")?;
        let rows = stmt
            .query_map([], |row| row.get(0))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(rows)
    }

    /// Add a new meal. Returns true if added, false if already exists.
    pub fn add_meal(&self, name: &str) -> Result<bool> {
        let max_order: i32 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM meals",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0);
        let result = self.conn.execute(
            "INSERT OR IGNORE INTO meals (name, sort_order) VALUES (?1, ?2)",
            params![name, max_order],
        )?;
        Ok(result > 0)
    }

    /// Rename a meal. Updates all diary entries that reference the old name.
    pub fn rename_meal(&self, old_name: &str, new_name: &str) -> Result<bool> {
        let updated = self.conn.execute(
            "UPDATE meals SET name = ?1 WHERE name = ?2",
            params![new_name, old_name],
        )?;
        if updated > 0 {
            self.conn.execute(
                "UPDATE diary_entries SET meal = ?1 WHERE meal = ?2",
                params![new_name, old_name],
            )?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Move a meal to appear before another meal in sort order.
    pub fn reorder_meal_before(&self, meal_to_move: &str, before_meal: &str) -> Result<()> {
        // Get current order
        let mut meals: Vec<(i64, String)> = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT id, name FROM meals ORDER BY sort_order")?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            for r in rows.flatten() {
                meals.push(r);
            }
        }

        // Remove the meal being moved
        let moved_idx = meals.iter().position(|(_, n)| n == meal_to_move);
        let moved = match moved_idx {
            Some(idx) => meals.remove(idx),
            None => return Ok(()),
        };

        // Insert before the target
        let target_idx = meals
            .iter()
            .position(|(_, n)| n == before_meal)
            .unwrap_or(meals.len());
        meals.insert(target_idx, moved);

        // Update sort_order for all meals
        for (i, (id, _)) in meals.iter().enumerate() {
            self.conn.execute(
                "UPDATE meals SET sort_order = ?1 WHERE id = ?2",
                params![i as i32, id],
            )?;
        }

        Ok(())
    }

    /// Remove a meal (only if no diary entries reference it).
    pub fn remove_meal(&self, name: &str) -> Result<bool> {
        let deleted = self.conn.execute(
            "DELETE FROM meals WHERE name = ?1 AND NOT EXISTS
             (SELECT 1 FROM diary_entries WHERE meal = ?1 AND deleted_at IS NULL)",
            [name],
        )?;
        Ok(deleted > 0)
    }

    // ── Per-Day Meals ─────────────────────────────────

    /// Display a day's slots, or the global template if it has none. Include
    /// unmatched entries on either kind of day without writing during browsing.
    pub fn get_daily_meals(&self, date: NaiveDate) -> Result<Vec<String>> {
        Ok(self.daily_meal_layout(date)?.names)
    }

    fn daily_meal_layout(&self, date: NaiveDate) -> Result<MealLayout> {
        let date_str = date.format("%Y-%m-%d").to_string();
        let mut stmt = self.conn.prepare(
            "SELECT meal_name, sort_order FROM daily_meals
             WHERE date = ?1 AND deleted_at IS NULL
             ORDER BY sort_order, meal_name",
        )?;
        let mut rows = stmt.query(params![date_str])?;
        let mut meals = Vec::new();
        let mut positions = Vec::new();
        while let Some(row) = rows.next()? {
            meals.push(row.get::<_, String>(0)?);
            positions.push(row.get(1)?);
        }
        if meals.is_empty() {
            meals = self.get_meals()?;
        }
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT meal FROM diary_entries
             WHERE date = ?1 AND deleted_at IS NULL
             ORDER BY meal",
        )?;
        for meal in stmt.query_map(params![date_str], |row| row.get::<_, String>(0))? {
            let meal = meal?;
            if !meals.contains(&meal) {
                meals.push(meal);
            }
        }
        Ok(MealLayout {
            names: meals,
            positions,
        })
    }

    /// Materialize missing slots before editing the displayed list.
    pub fn ensure_daily_meals(&self, date: NaiveDate) -> Result<()> {
        let date_str = date.format("%Y-%m-%d").to_string();
        let MealLayout { names, positions } = self.daily_meal_layout(date)?;
        let next_order = positions.last().map_or(0, |p| p.saturating_add(1));
        for (i, name) in names[positions.len()..].iter().enumerate() {
            self.conn.execute(
                "INSERT INTO daily_meals (date, meal_name, sort_order) VALUES (?1, ?2, ?3)
                 ON CONFLICT(date, meal_name) DO UPDATE
                   SET sort_order = ?3, deleted_at = NULL WHERE deleted_at IS NOT NULL",
                params![date_str, name, next_order.saturating_add(i as i64)],
            )?;
        }
        Ok(())
    }

    /// Add a meal to a specific date.
    pub fn add_daily_meal(&self, date: NaiveDate, name: &str) -> Result<bool> {
        self.ensure_daily_meals(date)?;
        let date_str = date.format("%Y-%m-%d").to_string();
        let already_live: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM daily_meals
             WHERE date = ?1 AND meal_name = ?2 AND deleted_at IS NULL",
                params![date_str, name],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if already_live > 0 {
            return Ok(false);
        }
        let max_order: i32 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM daily_meals
             WHERE date = ?1 AND deleted_at IS NULL",
                params![date_str],
                |row| row.get(0),
            )
            .unwrap_or(0);
        self.conn.execute(
            "INSERT INTO daily_meals (date, meal_name, sort_order) VALUES (?1, ?2, ?3)
             ON CONFLICT(date, meal_name) DO UPDATE
               SET sort_order = ?3, deleted_at = NULL",
            params![date_str, name, max_order],
        )?;
        Ok(true)
    }

    /// Rename a meal on a specific date. Also updates diary entries for that date.
    pub fn rename_daily_meal(
        &self,
        date: NaiveDate,
        old_name: &str,
        new_name: &str,
    ) -> Result<bool> {
        if old_name == new_name {
            return Ok(false);
        }
        let tx = self.conn.unchecked_transaction()?;
        self.ensure_daily_meals(date)?;
        let date_str = date.format("%Y-%m-%d").to_string();

        // Look up the old row's sort_order so the rename preserves slot
        // position. If the old row is absent (or already tombstoned), the
        // rename is a no-op.
        let sort_order: Option<i32> = self
            .conn
            .query_row(
                "SELECT sort_order FROM daily_meals
                 WHERE date = ?1 AND meal_name = ?2 AND deleted_at IS NULL",
                params![date_str, old_name],
                |row| row.get(0),
            )
            .ok();
        let Some(sort_order) = sort_order else {
            return Ok(false);
        };

        // Refuse to rename onto a slot that's already live on the same
        // date. The previous behaviour relied on the local UNIQUE
        // constraint surfacing as a raw SQL error — this gives the UI
        // a readable message instead.
        let live_collision: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM daily_meals
             WHERE date = ?1 AND meal_name = ?2 AND deleted_at IS NULL",
            params![date_str, new_name],
            |row| row.get(0),
        )?;
        if live_collision > 0 {
            anyhow::bail!("A meal named \"{}\" already exists on this date", new_name);
        }

        self.conn.execute(
            "UPDATE daily_meals
             SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE date = ?1 AND meal_name = ?2 AND deleted_at IS NULL",
            params![date_str, old_name],
        )?;
        self.conn.execute(
            "INSERT INTO daily_meals (date, meal_name, sort_order)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(date, meal_name) DO UPDATE SET
                 sort_order = excluded.sort_order,
                 deleted_at = NULL",
            params![date_str, new_name, sort_order],
        )?;

        // Repoint diary entries from the old slot to the new one. The
        // per-row touch-trigger bumps each entry's `updated_at` so the
        // rename propagates to peers without a second mutation pass.
        self.conn.execute(
            "UPDATE diary_entries SET meal = ?1 WHERE date = ?2 AND meal = ?3",
            params![new_name, date_str, old_name],
        )?;

        tx.commit()?;
        Ok(true)
    }

    /// Remove a meal from a specific date (only if no diary entries reference it on that date).
    pub fn remove_daily_meal(&self, date: NaiveDate, name: &str) -> Result<bool> {
        let tx = self.conn.unchecked_transaction()?;
        self.ensure_daily_meals(date)?;
        let date_str = date.format("%Y-%m-%d").to_string();
        let deleted = self.conn.execute(
            "UPDATE daily_meals
             SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE date = ?1 AND meal_name = ?2 AND deleted_at IS NULL AND NOT EXISTS
             (SELECT 1 FROM diary_entries WHERE date = ?1 AND meal = ?2 AND deleted_at IS NULL)",
            params![date_str, name],
        )?;
        tx.commit()?;
        Ok(deleted > 0)
    }

    /// Update sort_order for all daily meals on a date from a given order.
    pub fn set_daily_meal_order(&self, date: NaiveDate, meals: &[String]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        self.ensure_daily_meals(date)?;
        let date_str = date.format("%Y-%m-%d").to_string();
        for (i, name) in meals.iter().enumerate() {
            self.conn.execute(
                "UPDATE daily_meals SET sort_order = ?1 WHERE date = ?2 AND meal_name = ?3",
                params![i as i32, date_str, name],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn paste_diary(
        &self,
        date: NaiveDate,
        cursor: Option<&str>,
        copied_meals: &[String],
        entries: &[ClipboardEntry],
    ) -> Result<DiaryPaste> {
        let tx = self.conn.unchecked_transaction()?;
        let mut paste = DiaryPaste {
            date,
            added_meals: Vec::new(),
            entry_ids: Vec::with_capacity(entries.len()),
            original_layout: None,
        };
        if !copied_meals.is_empty() {
            let original = self.daily_meal_layout(date)?;
            let mut layout = original.names.clone();
            paste.original_layout = Some(original);
            let at = cursor
                .map(|name| {
                    layout
                        .iter()
                        .position(|m| m == name)
                        .map_or(layout.len(), |i| i + 1)
                })
                .unwrap_or(0);
            for (i, original) in copied_meals.iter().enumerate() {
                let mut name = original.clone();
                let mut suffix = 2;
                while layout.contains(&name) {
                    name = format!("{original} {suffix}");
                    suffix += 1;
                }
                layout.insert(at + i, name.clone());
                paste.added_meals.push(name);
            }
            let mut save = tx.prepare(
                "INSERT INTO daily_meals (date, meal_name, sort_order) VALUES (?1, ?2, ?3)
                 ON CONFLICT(date, meal_name) DO UPDATE
                    SET sort_order = excluded.sort_order, deleted_at = NULL
                 WHERE deleted_at IS NOT NULL OR sort_order != excluded.sort_order",
            )?;
            let day = date.to_string();
            for (order, name) in layout.iter().enumerate() {
                save.execute(params![day, name, i64::try_from(order)?])?;
            }
        }

        let targets = copied_meals
            .iter()
            .zip(&paste.added_meals)
            .collect::<std::collections::HashMap<_, _>>();
        for entry in entries {
            let meal = if copied_meals.is_empty() {
                cursor.unwrap_or("Lunch")
            } else {
                targets
                    .get(&entry.meal)
                    .ok_or_else(|| anyhow::anyhow!("Missing meal on clipboard"))?
                    .as_str()
            };
            paste.entry_ids.push(self.add_diary_entry(
                date,
                meal,
                entry.food_id,
                entry.serving_qty,
                entry.serving_unit.as_deref(),
                entry.gram_weight,
            )?);
        }
        tx.commit()?;
        Ok(paste)
    }

    pub fn undo_diary_paste(&self, paste: &DiaryPaste) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let day = paste.date.to_string();
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "UPDATE diary_entries SET deleted_at = ?1
             WHERE date = ?2 AND deleted_at IS NULL
               AND id IN (SELECT value FROM json_each(?3))",
            params![now, day, serde_json::to_string(&paste.entry_ids)?],
        )?;
        if let Some(original) = &paste.original_layout {
            tx.execute(
                "UPDATE daily_meals SET deleted_at = ?1
                 WHERE date = ?2 AND deleted_at IS NULL
                   AND meal_name IN (SELECT value FROM json_each(?3))
                   AND NOT EXISTS (SELECT 1 FROM diary_entries
                       WHERE date = ?2 AND meal = daily_meals.meal_name AND deleted_at IS NULL)",
                params![now, day, serde_json::to_string(&paste.added_meals)?],
            )?;
            // If another edit changed this layout, leave its headings alone.
            if self.get_daily_meals(paste.date)? == original.names {
                // Restore gaps too. A previous cut may need its old slot
                // when the user presses undo a second time.
                let mut restore = tx.prepare(
                    "UPDATE daily_meals SET sort_order = ?1
                     WHERE date = ?2 AND meal_name = ?3 AND deleted_at IS NULL AND sort_order != ?1",
                )?;
                for (name, pos) in original.names.iter().zip(&original.positions) {
                    restore.execute(params![pos, day, name])?;
                }
                let implicit = &original.names[original.positions.len()..];
                if !implicit.is_empty() {
                    tx.execute(
                        "UPDATE daily_meals SET deleted_at = ?1
                         WHERE date = ?2 AND deleted_at IS NULL
                           AND meal_name IN (SELECT value FROM json_each(?3))",
                        params![now, day, serde_json::to_string(implicit)?],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Append all diary entries from `from_date` onto `to_date` and
    /// add any meal slots from the source that the target doesn't
    /// already have. Returns the number of diary entries copied.
    pub fn copy_day(&self, from_date: NaiveDate, to_date: NaiveDate) -> Result<usize> {
        Ok(self.copy_day_report(from_date, to_date)?.foods)
    }

    pub fn copy_day_report(&self, from: NaiveDate, to: NaiveDate) -> Result<DayCounts> {
        anyhow::ensure!(from != to, "Choose two different dates");
        let tx = self.conn.unchecked_transaction()?;
        let counts = self.day_counts(from)?;
        if counts.foods + counts.activities > 0 {
            self.ensure_daily_meals(to)?;
            self.copy_day_onto(from, to)?;
            tx.commit()?;
        }
        Ok(counts)
    }

    pub fn day_counts(&self, date: NaiveDate) -> Result<DayCounts> {
        Ok(self.conn.query_row(
            "SELECT (SELECT count(*) FROM diary_entries WHERE date=?1 AND deleted_at IS NULL),
                    (SELECT count(*) FROM activity_entries WHERE date=?1 AND deleted_at IS NULL),
                    (SELECT count(*) FROM daily_meals WHERE date=?1 AND deleted_at IS NULL)",
            [date.to_string()],
            |r| {
                Ok(DayCounts {
                    foods: r.get::<_, i64>(0)? as usize,
                    activities: r.get::<_, i64>(1)? as usize,
                    meals: r.get::<_, i64>(2)? as usize,
                })
            },
        )?)
    }

    /// The TUI confirms meal layout removal. CLI day clear keeps the layout.
    pub fn clear_day(&self, date: NaiveDate, confirmed: Option<DayCounts>) -> Result<DayCounts> {
        let tx = self.conn.unchecked_transaction()?;
        let counts = self.day_counts(date)?;
        if let Some(expected) = confirmed {
            anyhow::ensure!(
                counts == expected,
                "Day changed. Review it before clearing."
            );
            tx.execute(
                "UPDATE daily_meals SET deleted_at = CURRENT_TIMESTAMP
                        WHERE date=?1 AND deleted_at IS NULL",
                [date.to_string()],
            )?;
        }
        tx.execute(
            "UPDATE activity_entries SET deleted_at = CURRENT_TIMESTAMP
                    WHERE date=?1 AND deleted_at IS NULL",
            [date.to_string()],
        )?;
        tx.execute(
            "UPDATE diary_entries SET deleted_at = CURRENT_TIMESTAMP
                    WHERE date=?1 AND deleted_at IS NULL",
            [date.to_string()],
        )?;
        tx.commit()?;
        Ok(counts)
    }

    /// [`Self::copy_day`] without stamping the target's meals first:
    /// for [`Self::clone_day`], whose target ends with the source's.
    fn copy_day_onto(&self, from_date: NaiveDate, to_date: NaiveDate) -> Result<usize> {
        let from_str = from_date.format("%Y-%m-%d").to_string();
        let to_str = to_date.format("%Y-%m-%d").to_string();
        let now = Utc::now().to_rfc3339();

        // Diary entries — pure append. Source rows are inserted with
        // their original sort_order; if the target already has entries
        // in those slots, the listing simply has more rows per meal
        // (the diary view sorts by sort_order and deduping isn't a
        // meaningful concept here — the user explicitly asked to add
        // yesterday's entries on top of today's).
        let mut stmt = self.conn.prepare(
            "SELECT meal, food_id, serving_qty, serving_unit, gram_weight, sort_order
             FROM diary_entries WHERE date = ?1 AND deleted_at IS NULL ORDER BY sort_order",
        )?;
        let entries: Vec<(String, i64, f64, Option<String>, f64, i32)> = stmt
            .query_map(params![from_str], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })?
            .filter_map(|r| r.ok())
            .collect();

        let count = entries.len();
        for (meal, food_id, serving_qty, serving_unit, gram_weight, sort_order) in &entries {
            self.conn.execute(
                "INSERT INTO diary_entries (date, meal, food_id, serving_qty, serving_unit, gram_weight, created_at, sort_order)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![to_str, meal, food_id, serving_qty, serving_unit, gram_weight, now, sort_order],
            )?;
        }

        // Activity entries — append onto target's existing list. Without
        // this, clone_day (which clears target's activities first) would
        // silently drop them; the user thinks "clone yesterday" copies
        // the whole loggable shape of the day and is then confused when
        // their workout from yesterday didn't make it across.
        // activity_catalog_id + duration_minutes carry through so the
        // activity stays linked to its MET entry and can still recompute
        // kcal if the user changes weight.
        let mut activity_stmt = self.conn.prepare(
            "SELECT name, kcal, included, activity_catalog_id, duration_minutes
             FROM activity_entries WHERE date = ?1 AND deleted_at IS NULL ORDER BY sort_order",
        )?;
        #[allow(
            clippy::type_complexity,
            reason = "one tuple field per SELECT column, destructured right below"
        )]
        let activities: Vec<(String, i32, bool, Option<i64>, Option<i32>)> = activity_stmt
            .query_map(params![from_str], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;

        if !activities.is_empty() {
            let next_activity_order: i32 = self
                .conn
                .query_row(
                    "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM activity_entries
                     WHERE date = ?1 AND deleted_at IS NULL",
                    params![to_str],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            for (i, (name, kcal, included, catalog_id, duration)) in activities.iter().enumerate() {
                self.conn.execute(
                    "INSERT INTO activity_entries (
                        date, name, kcal, included, sort_order, created_at,
                        activity_catalog_id, duration_minutes
                     )
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        to_str,
                        name,
                        kcal,
                        included,
                        next_activity_order + i as i32,
                        now,
                        catalog_id,
                        duration,
                    ],
                )?;
            }
        }

        // Daily meals — UNION the source's meal_names into the target.
        // Existing target meals stay put with their existing sort_order;
        // source-only meals get appended at the end. The previous
        // implementation soft-deleted all target meals and re-upserted
        // source's, which silently dropped any meal the user had added
        // to today that wasn't on yesterday — surprising behavior for
        // what the UI labeled as a "copy."
        let mut meal_stmt = self.conn.prepare(
            "SELECT meal_name FROM daily_meals
             WHERE date = ?1 AND deleted_at IS NULL ORDER BY sort_order",
        )?;
        let src_meal_names: Vec<String> = meal_stmt
            .query_map(params![from_str], |row| row.get(0))?
            .filter_map(|r| r.ok())
            .collect();

        if !src_meal_names.is_empty() {
            let mut next_order: i32 = self
                .conn
                .query_row(
                    "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM daily_meals
                     WHERE date = ?1 AND deleted_at IS NULL",
                    params![to_str],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            for name in &src_meal_names {
                let already_live: i64 = self
                    .conn
                    .query_row(
                        "SELECT COUNT(*) FROM daily_meals
                         WHERE date = ?1 AND meal_name = ?2 AND deleted_at IS NULL",
                        params![to_str, name],
                        |row| row.get(0),
                    )
                    .unwrap_or(0);
                if already_live > 0 {
                    continue;
                }
                self.conn.execute(
                    "INSERT INTO daily_meals (date, meal_name, sort_order)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(date, meal_name) DO UPDATE
                       SET sort_order = ?3, deleted_at = NULL",
                    params![to_str, name, next_order],
                )?;
                next_order += 1;
            }
        }

        Ok(count)
    }

    /// Replace `to_date` with `from_date`: soft-delete the target's
    /// diary entries, activity entries, and daily meal slots, then
    /// copy from source. Returns the number of diary entries copied
    /// (post-clear, pre-copy state is intentionally not reported —
    /// the UI surfaces a confirm dialog before this is called).
    ///
    /// All or nothing: the clear and the copy run in one transaction,
    /// so a copy that fails part way leaves the target as it was. A
    /// source with no entries and no activities returns `Ok(0)` and
    /// leaves the target alone rather than emptying it.
    pub fn clone_day(&self, from_date: NaiveDate, to_date: NaiveDate) -> Result<usize> {
        self.clone_day_checked(from_date, to_date, true)
    }

    pub fn has_day_content(&self, date: NaiveDate) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM diary_entries WHERE date = ?1 AND deleted_at IS NULL)
                 OR EXISTS(SELECT 1 FROM activity_entries WHERE date = ?1 AND deleted_at IS NULL)
                 OR EXISTS(SELECT 1 FROM daily_meals WHERE date = ?1 AND deleted_at IS NULL)",
            [date.to_string()],
            |row| row.get(0),
        )?)
    }

    /// Check the destination under the same writer lock as the replacement.
    pub fn clone_day_checked(
        &self,
        from_date: NaiveDate,
        to_date: NaiveDate,
        replace: bool,
    ) -> Result<usize> {
        Ok(self.clone_day_report(from_date, to_date, replace)?.foods)
    }

    pub fn clone_day_report(
        &self,
        from_date: NaiveDate,
        to_date: NaiveDate,
        replace: bool,
    ) -> Result<DayCounts> {
        anyhow::ensure!(from_date != to_date, "Choose two different dates");
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let to_str = to_date.to_string();
        let now_expr = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";
        let counts = self.day_counts(from_date)?;
        if counts.foods + counts.activities == 0 {
            return Ok(DayCounts::default());
        }

        anyhow::ensure!(
            replace || !self.has_day_content(to_date)?,
            "{to_date} already has entries, activities or meal slots. Confirm replacement first."
        );

        self.conn.execute(
            &format!(
                "UPDATE diary_entries SET deleted_at = {now_expr}
                 WHERE date = ?1 AND deleted_at IS NULL"
            ),
            params![to_str],
        )?;
        self.conn.execute(
            &format!(
                "UPDATE activity_entries SET deleted_at = {now_expr}
                 WHERE date = ?1 AND deleted_at IS NULL"
            ),
            params![to_str],
        )?;
        self.conn.execute(
            &format!(
                "UPDATE daily_meals SET deleted_at = {now_expr}
                 WHERE date = ?1 AND deleted_at IS NULL"
            ),
            params![to_str],
        )?;

        // Now `to_date` is empty; copy_day's "skip if already live"
        // guard becomes a no-op and source entries + meals land
        // unchanged.
        self.copy_day_onto(from_date, to_date)?;
        tx.commit()?;
        Ok(counts)
    }

    // ── Day templates ────────────────────────────────
    //
    // A template is a saved day, decoupled from any date. `copy_day`
    // already moves entries between two dates; a template is the same
    // shape frozen so the source day can change or be deleted without
    // taking the saved pattern with it.
    //
    // Two ways in: the user saves a day they like, or the template is
    // marked default and gets stamped onto new days automatically.
    // `day_template_applications` records which dates have been stamped
    // so emptying a day on purpose doesn't get undone on the next visit.

    /// Freeze `date`'s diary entries into a reusable template. Returns
    /// the new template id. An empty day is allowed — the user may want
    /// to build one up entry by entry.
    pub fn save_day_as_template(&self, date: NaiveDate, name: &str) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        let date_str = date.format("%Y-%m-%d").to_string();
        let now = Utc::now().to_rfc3339();

        self.conn.execute(
            "INSERT INTO day_templates (name, created_at, updated_at) VALUES (?1, ?2, ?2)",
            params![name, now],
        )?;
        let template_id = self.conn.last_insert_rowid();

        self.conn.execute(
            "INSERT INTO day_template_entries
                 (template_id, meal, food_id, serving_qty, serving_unit,
                  gram_weight, sort_order, updated_at)
             SELECT ?1, meal, food_id, serving_qty, serving_unit,
                    gram_weight, sort_order, ?2
             FROM diary_entries
             WHERE date = ?3 AND deleted_at IS NULL",
            params![template_id, now, date_str],
        )?;

        tx.commit()?;
        Ok(template_id)
    }

    /// Templates the user can choose from, newest first. Soft-deleted
    /// rows are excluded.
    pub fn list_day_templates(&self) -> Result<Vec<DayTemplate>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.name, t.is_default,
                    (SELECT COUNT(*) FROM day_template_entries e
                      WHERE e.template_id = t.id AND e.deleted_at IS NULL)
             FROM day_templates t
             WHERE t.deleted_at IS NULL
             ORDER BY t.is_default DESC, t.created_at DESC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(DayTemplate {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    is_default: row.get::<_, i64>(2)? != 0,
                    entry_count: row.get::<_, i64>(3)? as usize,
                })
            })?
            .filter_map(|r| r.ok())
            .collect();
        Ok(rows)
    }

    /// Stamp a template onto `date`. `replace` first soft-deletes the
    /// day's existing entries — the same split as clone_day vs copy_day,
    /// and the UI is responsible for confirming before passing true.
    /// Returns how many entries were written.
    pub fn apply_day_template(
        &self,
        template_id: i64,
        date: NaiveDate,
        replace: bool,
    ) -> Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let written = self.apply_template_rows(template_id, date, replace)?;
        tx.commit()?;
        Ok(written)
    }

    // Both explicit application and the default-on-first-visit path own a transaction.
    fn apply_template_rows(
        &self,
        template_id: i64,
        date: NaiveDate,
        replace: bool,
    ) -> Result<usize> {
        let count: Option<i64> = self.conn.query_row(
            "SELECT (SELECT count(*) FROM day_template_entries WHERE template_id = ?1 AND deleted_at IS NULL)
             FROM day_templates WHERE id = ?1 AND deleted_at IS NULL",
            [template_id], |r| r.get(0),
        ).optional()?;
        let expected = count.ok_or_else(|| anyhow::anyhow!("Template no longer exists"))?;
        anyhow::ensure!(
            !replace || expected > 0,
            "Cannot replace a day with an empty template"
        );
        let date_str = date.format("%Y-%m-%d").to_string();
        let now = Utc::now().to_rfc3339();

        // The template's meals join the ones the day shows, the global
        // template on a day with no meal rows yet.
        self.ensure_daily_meals(date)?;

        if replace {
            self.conn.execute(
                "UPDATE diary_entries SET deleted_at = ?1, updated_at = ?1
                 WHERE date = ?2 AND deleted_at IS NULL",
                params![now, date_str],
            )?;
        }

        // Meal slots first: an entry whose meal has no slot on the target
        // day would render under a heading the day doesn't have.
        self.conn.execute(
            "INSERT OR IGNORE INTO daily_meals (date, meal_name, sort_order, updated_at)
             SELECT ?1, e.meal, MIN(e.sort_order), ?2
             FROM day_template_entries e
             WHERE e.template_id = ?3 AND e.deleted_at IS NULL
             GROUP BY e.meal",
            params![date_str, now, template_id],
        )?;
        // A slot the user had previously removed comes back when the
        // template puts food in it again.
        self.conn.execute(
            "UPDATE daily_meals SET deleted_at = NULL, updated_at = ?2
             WHERE date = ?1 AND deleted_at IS NOT NULL
               AND meal_name IN (SELECT DISTINCT meal FROM day_template_entries
                                  WHERE template_id = ?3 AND deleted_at IS NULL)",
            params![date_str, now, template_id],
        )?;

        let written = self.conn.execute(
            "INSERT INTO diary_entries
                 (date, meal, food_id, serving_qty, serving_unit,
                  gram_weight, created_at, sort_order)
             SELECT ?1, meal, food_id, serving_qty, serving_unit,
                    gram_weight, ?2, sort_order
             FROM day_template_entries
             WHERE template_id = ?3 AND deleted_at IS NULL
             ORDER BY sort_order",
            params![date_str, now, template_id],
        )?;

        anyhow::ensure!(
            written as i64 == expected,
            "Incomplete template. Day unchanged."
        );
        self.conn.execute(
            "INSERT OR REPLACE INTO day_template_applications
                 (date, template_id, applied_at) VALUES (?1, ?2, ?3)",
            params![date_str, template_id, now],
        )?;

        Ok(written)
    }

    pub fn delete_day_template(&self, template_id: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE day_templates SET deleted_at = ?1, updated_at = ?1, is_default = 0
             WHERE id = ?2 AND deleted_at IS NULL",
            params![now, template_id],
        )?;
        self.conn.execute(
            "UPDATE day_template_entries SET deleted_at = ?1, updated_at = ?1
             WHERE template_id = ?2 AND deleted_at IS NULL",
            params![now, template_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Mark one template as the one applied to new days, or clear the
    /// setting with `None`. The partial unique index guarantees at most
    /// one default, so the clear has to happen before the set.
    pub fn set_default_day_template(&self, template_id: Option<i64>) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE day_templates SET is_default = 0, updated_at = ?1 WHERE is_default = 1",
            params![now],
        )?;
        if let Some(id) = template_id {
            self.conn.execute(
                "UPDATE day_templates SET is_default = 1, updated_at = ?1
                 WHERE id = ?2 AND deleted_at IS NULL",
                params![now, id],
            )?;
        }
        Ok(())
    }

    /// The default template's id, if one is set.
    pub fn default_day_template(&self) -> Result<Option<i64>> {
        let id = self
            .conn
            .query_row(
                "SELECT id FROM day_templates
                 WHERE is_default = 1 AND deleted_at IS NULL LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(id)
    }

    pub fn maybe_apply_default_template(&self, date: NaiveDate) -> Result<Option<usize>> {
        if date != Local::now().date_naive() {
            return Ok(None);
        }
        let Some(template_id) = self.default_day_template()? else {
            return Ok(None);
        };
        // Keep the two checks, meal creation and application marker in one
        // transaction so another local writer cannot interleave a second stamp.
        let tx = self.conn.unchecked_transaction()?;
        let used: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM day_template_applications WHERE date = ?1)
                 OR EXISTS(SELECT 1 FROM diary_entries WHERE date = ?1)",
            [date.to_string()],
            |row| row.get(0),
        )?;
        if used {
            return Ok(None);
        }
        let count = self.apply_template_rows(template_id, date, false)?;
        tx.commit()?;
        Ok(Some(count))
    }

    pub fn has_food_data(&self) -> bool {
        self.conn
            .query_row("SELECT COUNT(*) FROM foods", [], |row| row.get::<_, i64>(0))
            .unwrap_or(0)
            > 0
    }

    /// Rank foods by frequency, breaking ties by the most recent live entry.
    /// Entry ids follow insertion order even when the meal date is backdated.
    pub fn food_history(&self) -> std::collections::HashMap<i64, (u32, i64)> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT food_id, COUNT(*), MAX(id) FROM diary_entries
                 WHERE deleted_at IS NULL GROUP BY food_id",
            )
            .unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect()
    }

    /// Get the most frequently logged foods, ordered by frequency then recency.
    pub fn frequent_foods(&self, limit: usize) -> Vec<(i64, String, Option<String>)> {
        let mut stmt = self.conn.prepare(
            "SELECT de.food_id, f.description, f.brand, COUNT(*) as cnt, MAX(de.created_at) as last_used
             FROM diary_entries de
             JOIN foods f ON f.id = de.food_id
             WHERE de.deleted_at IS NULL AND f.deleted_at IS NULL
             GROUP BY de.food_id
             ORDER BY cnt DESC, last_used DESC
             LIMIT ?1",
        ).unwrap();
        stmt.query_map(params![limit as i64], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .unwrap()
        .filter_map(|r| r.ok())
        .collect()
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Mutable connection access — needed by callers that open a
    /// transaction (rusqlite's `Connection::transaction` requires
    /// `&mut self`). Used today by the CSV import module which writes
    /// across many tables atomically.
    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub fn data_version(&self) -> i64 {
        self.conn
            .query_row("PRAGMA data_version", [], |r| r.get(0))
            .unwrap_or(0)
    }

    /// Rows this connection has changed since it opened. With
    /// [`Self::data_version`] (other connections' commits), a stamp that
    /// moves whenever the data does: a cache of what was read can key
    /// on the pair.
    pub fn total_changes(&self) -> i64 {
        self.conn
            .query_row("SELECT total_changes()", [], |r| r.get(0))
            .unwrap_or(0)
    }
    pub fn all_food_ids_and_descriptions(&self) -> Result<Vec<(i64, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, description FROM foods ORDER BY description")?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(rows)
    }

    /// Get a food by ID with its category name.
    pub fn get_food(&self, food_id: i64) -> Result<Option<Food>> {
        let mut stmt = self.conn.prepare(
            "SELECT f.id, f.description, c.name, f.is_custom, f.is_recipe
             FROM foods f
             LEFT JOIN food_categories c ON c.id = f.category_id
             WHERE f.id = ?1 AND f.deleted_at IS NULL",
        )?;
        let result = stmt.query_row(params![food_id], |row| {
            Ok(Food {
                id: row.get(0)?,
                description: row.get(1)?,
                category: row.get(2)?,
                is_custom: row.get::<_, i32>(3)? != 0,
                is_recipe: row.get::<_, i32>(4)? != 0,
            })
        });
        match result {
            Ok(food) => Ok(Some(food)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Read one row per hit. A missing energy measurement stays unknown.
    pub fn search_macros(&self, food_id: i64) -> Result<crate::search::RowMacros> {
        let mut query = self.conn.prepare_cached(
            "SELECT MAX(CASE WHEN nutrient_id = ?2 THEN amount END),
                    MAX(CASE WHEN nutrient_id = ?3 THEN amount END),
                    MAX(CASE WHEN nutrient_id = ?4 THEN amount END),
                    MAX(CASE WHEN nutrient_id = ?5 THEN amount END)
             FROM food_nutrients WHERE food_id = ?1 AND nutrient_id IN (?2, ?3, ?4, ?5)",
        )?;
        Ok(query.query_row(
            params![food_id, ENERGY_KCAL, PROTEIN, CARBOHYDRATE, TOTAL_FAT],
            |row| {
                Ok(crate::search::RowMacros {
                    kcal: row.get(0)?,
                    protein: row.get(1)?,
                    carbs: row.get(2)?,
                    fat: row.get(3)?,
                })
            },
        )?)
    }

    /// Get macro summary for a food per 100g.
    pub fn get_food_macros(&self, food_id: i64) -> Result<MacroSummary> {
        let get = |nid: i64| -> f64 {
            self.conn
                .query_row(
                    "SELECT amount FROM food_nutrients WHERE food_id = ?1 AND nutrient_id = ?2",
                    params![food_id, nid],
                    |row| row.get(0),
                )
                .unwrap_or(0.0)
        };
        Ok(MacroSummary {
            calories: get(ENERGY_KCAL),
            protein: get(PROTEIN),
            carbs: get(CARBOHYDRATE),
            fat: get(TOTAL_FAT),
            fiber: get(FIBER),
            sugar: get(SUGAR),
            saturated_fat: get(SATURATED_FAT),
        })
    }

    /// Get all nutrient values for a food (per 100g).
    pub fn get_food_nutrients(&self, food_id: i64) -> Result<Vec<NutrientValue>> {
        let mut stmt = self.conn.prepare(
            "SELECT fn.nutrient_id, n.name, n.unit, fn.amount
             FROM food_nutrients fn
             JOIN nutrients n ON n.id = fn.nutrient_id
             WHERE fn.food_id = ?1
             ORDER BY n.display_order, n.name",
        )?;
        let rows = stmt
            .query_map(params![food_id], |row| {
                Ok(NutrientValue {
                    nutrient_id: row.get(0)?,
                    nutrient_name: row.get(1)?,
                    unit: row.get(2)?,
                    amount: row.get(3)?,
                })
            })?
            .filter_map(|r| r.ok())
            .collect();
        Ok(rows)
    }

    /// Returns the source code (e.g. "branded", "sr_legacy", "fndds")
    /// for a food. None for custom foods, recipes, or unknown ids.
    /// Used by `search --json` so AI agents can disambiguate hits
    /// without an extra `food <id>` round-trip per candidate.
    pub fn get_food_source_code(&self, food_id: i64) -> Option<String> {
        self.conn
            .query_row(
                "SELECT s.code FROM foods f
                 LEFT JOIN food_sources s ON s.id = f.source_id
                 WHERE f.id = ?1",
                params![food_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .ok()
            .flatten()
    }

    /// One row per ranked id, including repeated ids and foods missing
    /// nutrients or portions. Bind the list as one parameter so even a
    /// large search stays below SQLite's host parameter limit.
    pub fn search_details(&self, ids: &[i64]) -> Result<Vec<SearchDetails>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT s.code, n.amount, p.gram_weight, p.description, p.unit
             FROM json_each(?1) hit
             LEFT JOIN foods f ON f.id = hit.value
             LEFT JOIN food_sources s ON s.id = f.source_id
             LEFT JOIN food_portions p ON p.id = (
                 SELECT id FROM food_portions WHERE food_id = hit.value ORDER BY id LIMIT 1
             )
             LEFT JOIN food_nutrients n ON n.food_id = hit.value AND n.nutrient_id = ?2
             ORDER BY hit.key",
        )?;
        let rows = stmt.query_map(params![serde_json::to_string(ids)?, ENERGY_KCAL], |row| {
            let source: Option<String> = row.get(0)?;
            let grams: Option<f64> = row.get(2)?;
            let label: Option<String> = row.get(3)?;
            let unit: Option<String> = row.get(4)?;
            let named = grams.is_some_and(|g| {
                crate::food::use_first_portion(
                    source.as_deref(),
                    g,
                    unit.as_deref().unwrap_or_default(),
                    label.as_deref(),
                )
            });
            Ok(SearchDetails {
                source,
                calories_per_100g: row.get(1)?,
                default_portion_g: if named { grams } else { Some(100.0) },
                default_portion_label: if named { label.or(unit) } else { None },
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Get available portions for a food.
    pub fn get_food_portions(&self, food_id: i64) -> Result<Vec<FoodPortion>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, food_id, amount, unit, gram_weight, description
             FROM food_portions WHERE food_id = ?1 ORDER BY id",
        )?;
        let rows = stmt
            .query_map(params![food_id], |row| {
                Ok(FoodPortion {
                    id: row.get(0)?,
                    food_id: row.get(1)?,
                    amount: row.get(2)?,
                    unit: row.get(3)?,
                    gram_weight: row.get(4)?,
                    description: row.get(5)?,
                })
            })?
            .filter_map(|r| r.ok())
            .collect();
        Ok(rows)
    }

    // ── Diary CRUD ───────────────────────────────────────

    /// Add a diary entry.
    pub fn add_diary_entry(
        &self,
        date: NaiveDate,
        meal: &str,
        food_id: i64,
        serving_qty: f64,
        serving_unit: Option<&str>,
        gram_weight: f64,
    ) -> Result<i64> {
        let now = Utc::now().to_rfc3339();
        let date_str = date.format("%Y-%m-%d").to_string();

        let sort_order: i32 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM diary_entries WHERE date = ?1 AND meal = ?2",
                params![date_str, meal],
                |row| row.get(0),
            )
            .unwrap_or(0);

        self.conn.execute(
            "INSERT INTO diary_entries (date, meal, food_id, serving_qty, serving_unit, gram_weight, created_at, sort_order)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![date_str, meal, food_id, serving_qty, serving_unit, gram_weight, now, sort_order],
        )?;

        Ok(self.conn.last_insert_rowid())
    }

    /// The serving the user last logged for this food: quantity, unit
    /// label, and gram weight. Used to pre-fill the serving prompt so a
    /// food you eat the same way every time doesn't have to be re-typed
    /// — the single most repeated interaction after picking the food.
    ///
    /// Ordered by `created_at` then `id`: two entries logged inside the
    /// same second would otherwise tie, and the id breaks it toward the
    /// one actually added last.
    pub fn last_serving_for_food(
        &self,
        food_id: i64,
    ) -> Result<Option<(f64, Option<String>, f64)>> {
        let row = self
            .conn
            .query_row(
                "SELECT serving_qty, serving_unit, gram_weight
                 FROM diary_entries
                 WHERE food_id = ?1 AND deleted_at IS NULL
                 ORDER BY created_at DESC, id DESC
                 LIMIT 1",
                params![food_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(row)
    }

    /// Get all diary entries for a date with food info and macros.
    pub fn get_diary_entries(&self, date: NaiveDate) -> Result<Vec<DiaryEntry>> {
        self.diary_rows("de.date = ?1", date.to_string())
    }

    pub fn diary_entry(&self, id: i64) -> Result<DiaryEntry> {
        self.diary_rows("de.id = ?1", id)?
            .pop()
            .ok_or_else(|| anyhow::anyhow!("Diary entry #{} not found.", id))
    }

    /// All dates in chronological order for a complete export.
    pub fn all_diary_entries(&self) -> Result<Vec<DiaryEntry>> {
        self.diary_rows("?1", true)
    }

    // Only internal SQL fragments go here. Bind the lookup value separately
    // so SQLite can use the primary key or the index on date.
    fn diary_rows(
        &self,
        predicate: &'static str,
        value: impl rusqlite::ToSql,
    ) -> Result<Vec<DiaryEntry>> {
        let sql = format!(
            "SELECT de.id, de.date, de.meal, de.food_id,
                    COALESCE(f.description, 'Food #' || de.food_id) AS description,
                    de.serving_qty, de.serving_unit, de.gram_weight, de.sort_order,
                    (SELECT amount FROM food_nutrients WHERE food_id = de.food_id AND nutrient_id = ?2) as cal,
                    (SELECT amount FROM food_nutrients WHERE food_id = de.food_id AND nutrient_id = ?3) as prot,
                    (SELECT amount FROM food_nutrients WHERE food_id = de.food_id AND nutrient_id = ?4) as carb,
                    (SELECT amount FROM food_nutrients WHERE food_id = de.food_id AND nutrient_id = ?5) as fat
             FROM diary_entries de
             LEFT JOIN foods f ON f.id = de.food_id
             WHERE {predicate} AND de.deleted_at IS NULL
             ORDER BY de.date,
                COALESCE((SELECT sort_order FROM meals WHERE name = de.meal), 999),
                de.sort_order, de.id",
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(
                params![value, ENERGY_KCAL, PROTEIN, CARBOHYDRATE, TOTAL_FAT],
                |row| {
                    let gram_weight: f64 = row.get(7)?;
                    let scale = gram_weight / 100.0;
                    let cal_per100: Option<f64> = row.get(9)?;
                    let prot_per100: Option<f64> = row.get(10)?;
                    let carb_per100: Option<f64> = row.get(11)?;
                    let fat_per100: Option<f64> = row.get(12)?;
                    let id: i64 = row.get(0)?;
                    let date = row.get::<_, String>(1)?.parse().map_err(|_| {
                        rusqlite::Error::FromSqlConversionFailure(
                            1, rusqlite::types::Type::Text,
                            format!("Diary entry #{id} has an invalid date. Back up the diary and compare the original export with import-data --dry-run before deleting and re-entering this entry.").into()
                        )
                    })?;
                    Ok(DiaryEntry {
                        id,
                        date,
                        meal: row.get(2)?,
                        food_id: row.get(3)?,
                        food_name: row.get(4)?,
                        serving_qty: row.get(5)?,
                        serving_unit: row.get(6)?,
                        gram_weight,
                        calories: cal_per100.map(|amount| amount * scale),
                        protein: prot_per100.map(|amount| amount * scale),
                        carbs: carb_per100.map(|amount| amount * scale),
                        fat: fat_per100.map(|amount| amount * scale),
                        sort_order: row.get(8)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<_>>()?;

        Ok(rows)
    }

    /// A prompt must still refer to the same live row on the same date.
    pub fn delete_confirmed(&self, date: NaiveDate, id: i64, activity: bool) -> Result<()> {
        let sql = if activity {
            "UPDATE activity_entries SET deleted_at = CURRENT_TIMESTAMP
             WHERE id = ?1 AND date = ?2 AND deleted_at IS NULL"
        } else {
            "UPDATE diary_entries SET deleted_at = CURRENT_TIMESTAMP
             WHERE id = ?1 AND date = ?2 AND deleted_at IS NULL"
        };
        let changed = self.conn.execute(sql, params![id, date.to_string()])?;
        anyhow::ensure!(changed == 1, "Entry changed. Nothing deleted.");
        Ok(())
    }

    pub fn delete_diary_entry(&self, entry_id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE diary_entries
             SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1",
            params![entry_id],
        )?;
        Ok(())
    }

    pub fn restore_diary_entries(&self, entry_ids: &[i64]) -> Result<usize> {
        let mut restored = 0;
        for id in entry_ids {
            restored += self.conn.execute(
                "UPDATE diary_entries SET deleted_at = NULL
                  WHERE id = ?1 AND deleted_at IS NOT NULL",
                params![id],
            )?;
        }
        Ok(restored)
    }

    /// Bring back a day's meal row that a cut soft-deleted, at its old
    /// position (same reasoning as [`Self::restore_diary_entries`]). A
    /// live row is left as it is.
    pub fn restore_daily_meal(
        &self,
        date: NaiveDate,
        meal_name: &str,
        sort_order: i32,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO daily_meals (date, meal_name, sort_order) VALUES (?1, ?2, ?3)
             ON CONFLICT(date, meal_name) DO UPDATE
               SET sort_order = excluded.sort_order, deleted_at = NULL
               WHERE daily_meals.deleted_at IS NOT NULL",
            params![date.format("%Y-%m-%d").to_string(), meal_name, sort_order],
        )?;
        Ok(())
    }

    /// Remove just the copied rows. A whole-meal cut must leave no unseen
    /// entries behind, including rows added by another writer since the copy.
    pub(crate) fn cut_rows(
        &self,
        date: NaiveDate,
        ids: &[i64],
        meals: &[String],
    ) -> Result<Vec<(String, i32)>> {
        let tx = self.conn.unchecked_transaction()?;
        if !meals.is_empty() {
            self.ensure_daily_meals(date)?;
        }
        for &id in ids {
            self.delete_confirmed(date, id, false)?;
        }
        let mut removed = Vec::new();
        for meal in meals {
            let position = tx
                .query_row(
                    "UPDATE daily_meals SET deleted_at = CURRENT_TIMESTAMP
                 WHERE date=?1 AND meal_name=?2 AND deleted_at IS NULL
                   AND NOT EXISTS (SELECT 1 FROM diary_entries
                       WHERE date=?1 AND meal=?2 AND deleted_at IS NULL)
                 RETURNING sort_order",
                    params![date.to_string(), meal],
                    |row| row.get(0),
                )
                .map_err(|error| match error {
                    rusqlite::Error::QueryReturnedNoRows => {
                        anyhow::anyhow!("Meal changed. Retry the cut.")
                    }
                    other => other.into(),
                })?;
            removed.push((meal.clone(), position));
        }
        tx.commit()?;
        Ok(removed)
    }

    pub(crate) fn restore_cut(
        &self,
        date: NaiveDate,
        ids: &[i64],
        meals: &[(String, i32)],
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for (meal, order) in meals {
            self.restore_daily_meal(date, meal, *order)?;
        }
        self.restore_diary_entries(ids)?;
        tx.commit()?;
        Ok(())
    }

    pub fn soft_delete_meal(&mut self, date: NaiveDate, meal_name: &str) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        self.ensure_daily_meals(date)?;
        let date_str = date.format("%Y-%m-%d").to_string();
        tx.execute(
            "UPDATE diary_entries
                SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
              WHERE date = ?1 AND meal = ?2 AND deleted_at IS NULL",
            params![date_str, meal_name],
        )?;
        tx.execute(
            "UPDATE daily_meals
                SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
              WHERE date = ?1 AND meal_name = ?2 AND deleted_at IS NULL",
            params![date_str, meal_name],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Update serving size of a diary entry.
    pub fn update_diary_entry_serving(
        &self,
        entry_id: i64,
        serving_qty: f64,
        gram_weight: f64,
    ) -> Result<()> {
        self.set_serving(entry_id, serving_qty, gram_weight, None)
    }

    pub fn set_serving(
        &self,
        entry_id: i64,
        serving_qty: f64,
        gram_weight: f64,
        unit: Option<&str>,
    ) -> Result<()> {
        self.set_serving_and_meal(entry_id, serving_qty, gram_weight, unit, None)
    }

    /// A single statement keeps a meal change and the new amount together.
    pub(crate) fn set_serving_and_meal(
        &self,
        entry_id: i64,
        serving_qty: f64,
        gram_weight: f64,
        unit: Option<&str>,
        meal: Option<&str>,
    ) -> Result<()> {
        anyhow::ensure!(
            serving_qty.is_finite()
                && serving_qty > 0.0
                && gram_weight.is_finite()
                && gram_weight > 0.0,
            "Serving quantity and weight must be positive finite numbers"
        );
        let changed = self.conn.execute(
            "UPDATE diary_entries SET serving_qty = ?1, gram_weight = ?2, serving_unit = ?3,
                                      meal = COALESCE(?5, meal)
             WHERE id = ?4 AND deleted_at IS NULL",
            params![serving_qty, gram_weight, unit, entry_id, meal],
        )?;
        anyhow::ensure!(changed == 1, "Diary entry #{entry_id} not found.");
        Ok(())
    }

    /// Swap sort_order between two diary entries (for reordering within a meal).
    pub fn swap_diary_sort_order(&self, id_a: i64, id_b: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        // Imported, moved and copied rows can share a position. Start with the
        // visible order, then assign unique positions so a swap always sticks.
        let mut ids = tx
            .prepare(
                "SELECT id FROM diary_entries WHERE deleted_at IS NULL AND (date, meal) =
             (SELECT date, meal FROM diary_entries WHERE id=?1 AND deleted_at IS NULL)
             ORDER BY sort_order, id",
            )?
            .query_map([id_a], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let position = |id| {
            ids.iter()
                .position(|&item| item == id)
                .ok_or_else(|| anyhow::anyhow!("Entry is no longer in this meal"))
        };
        let (a, b) = (position(id_a)?, position(id_b)?);
        ids.swap(a, b);
        for (index, id) in ids.into_iter().enumerate() {
            tx.execute(
                "UPDATE diary_entries SET sort_order=?1 WHERE id=?2",
                params![index as i64, id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Insert at a visible row index. Save the original index for undo even
    /// when earlier imports left gaps or ties in the stored sort order.
    pub(crate) fn position_entry(
        &self,
        id: i64,
        source: &str,
        destination: &str,
        index: usize,
    ) -> Result<usize> {
        anyhow::ensure!(!destination.trim().is_empty(), "Choose a meal");
        let tx = self.conn.unchecked_transaction()?;
        let rows = |meal: &str| -> Result<Vec<i64>> {
            Ok(tx
                .prepare(
                    "SELECT id FROM diary_entries WHERE deleted_at IS NULL
                 AND date=(SELECT date FROM diary_entries WHERE id=?1) AND meal=?2
                 ORDER BY sort_order, id",
                )?
                .query_map(params![id, meal], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        };
        let mut ids = rows(source)?;
        let old = ids
            .iter()
            .position(|&i| i == id)
            .ok_or_else(|| anyhow::anyhow!("Entry is no longer in this meal"))?;
        if source == destination {
            ids.remove(old);
        } else {
            ids = rows(destination)?;
        }
        ids.insert(index.min(ids.len()), id);
        for (order, item) in ids.into_iter().enumerate() {
            tx.execute(
                "UPDATE diary_entries SET meal=?1, sort_order=?2
                 WHERE id=?3 AND (meal<>?1 OR sort_order<>?2)",
                params![destination, order as i64, item],
            )?;
        }
        tx.commit()?;
        Ok(old)
    }

    /// Move a diary entry to a different meal.
    pub fn move_diary_entry(&self, entry_id: i64, new_meal: &str) -> Result<()> {
        anyhow::ensure!(!new_meal.trim().is_empty(), "Choose a meal");
        self.conn.execute(
            "UPDATE diary_entries SET meal = ?1, sort_order =
                (SELECT COALESCE(MAX(sort_order), -1) + 1 FROM diary_entries
                 WHERE date=(SELECT date FROM diary_entries WHERE id=?2)
                   AND meal=?1 AND deleted_at IS NULL)
             WHERE id = ?2 AND meal <> ?1 AND deleted_at IS NULL",
            params![new_meal, entry_id],
        )?;
        Ok(())
    }

    /// Get daily macro totals for a date.
    pub fn daily_macro_totals(&self, date: NaiveDate) -> Result<MacroSummary> {
        let date_str = date.format("%Y-%m-%d").to_string();
        let mut stmt = self.conn.prepare(
            "SELECT
                COALESCE(SUM(COALESCE((SELECT amount FROM food_nutrients WHERE food_id = de.food_id AND nutrient_id = ?2), 0) * de.gram_weight / 100.0), 0),
                COALESCE(SUM(COALESCE((SELECT amount FROM food_nutrients WHERE food_id = de.food_id AND nutrient_id = ?3), 0) * de.gram_weight / 100.0), 0),
                COALESCE(SUM(COALESCE((SELECT amount FROM food_nutrients WHERE food_id = de.food_id AND nutrient_id = ?4), 0) * de.gram_weight / 100.0), 0),
                COALESCE(SUM(COALESCE((SELECT amount FROM food_nutrients WHERE food_id = de.food_id AND nutrient_id = ?5), 0) * de.gram_weight / 100.0), 0),
                COALESCE(SUM(COALESCE((SELECT amount FROM food_nutrients WHERE food_id = de.food_id AND nutrient_id = ?6), 0) * de.gram_weight / 100.0), 0),
                COALESCE(SUM(COALESCE((SELECT amount FROM food_nutrients WHERE food_id = de.food_id AND nutrient_id = ?7), 0) * de.gram_weight / 100.0), 0),
                COALESCE(SUM(COALESCE((SELECT amount FROM food_nutrients WHERE food_id = de.food_id AND nutrient_id = ?8), 0) * de.gram_weight / 100.0), 0)
             FROM diary_entries de
             WHERE de.date = ?1 AND de.deleted_at IS NULL",
        )?;

        let summary = stmt.query_row(
            params![
                date_str,
                ENERGY_KCAL,
                PROTEIN,
                CARBOHYDRATE,
                TOTAL_FAT,
                FIBER,
                SUGAR,
                SATURATED_FAT
            ],
            |row| {
                Ok(MacroSummary {
                    calories: row.get(0)?,
                    protein: row.get(1)?,
                    carbs: row.get(2)?,
                    fat: row.get(3)?,
                    fiber: row.get(4)?,
                    sugar: row.get(5)?,
                    saturated_fat: row.get(6)?,
                })
            },
        )?;

        Ok(summary)
    }

    /// Get all nutrient totals for a date (for the full dashboard).
    pub fn daily_nutrient_totals(&self, date: NaiveDate) -> Result<Vec<NutrientValue>> {
        Ok(self.nutrient_report(date)?.totals)
    }

    /// Count every live diary entry, including foods without a single
    /// reported nutrient. A recorded zero still counts toward coverage.
    pub fn nutrient_report(&self, date: NaiveDate) -> Result<NutrientReport> {
        let mut stmt = self.conn.prepare(
            "WITH day AS (
                SELECT food_id, gram_weight FROM diary_entries
                WHERE date = ?1 AND deleted_at IS NULL
             )
             SELECT n.id, n.name, n.unit,
                    SUM(fn.amount * day.gram_weight / 100.0),
                    COUNT(fn.amount), (SELECT COUNT(*) FROM day)
             FROM day
             LEFT JOIN food_nutrients fn ON fn.food_id = day.food_id
             LEFT JOIN nutrients n ON n.id = fn.nutrient_id
             GROUP BY n.id
             ORDER BY n.display_order, n.name",
        )?;
        let mut rows = stmt.query(params![date.to_string()])?;
        let mut report = NutrientReport::default();
        while let Some(row) = rows.next()? {
            report.entries = row.get::<_, i64>(5)? as usize;
            if let (Some(nutrient_id), Some(amount)) = (row.get(0)?, row.get(3)?) {
                report
                    .counts
                    .insert(nutrient_id, row.get::<_, i64>(4)? as usize);
                report.totals.push(NutrientValue {
                    nutrient_id,
                    nutrient_name: row.get(1)?,
                    unit: row.get(2)?,
                    amount,
                });
            }
        }
        Ok(report)
    }

    /// Per-food breakdown for a single nutrient on a given day.
    /// Returns `(food_name, amount)` sorted descending by contribution.
    pub fn nutrient_breakdown_by_food(
        &self,
        date: NaiveDate,
        nutrient_id: i64,
    ) -> Vec<(String, f64)> {
        let date_str = date.format("%Y-%m-%d").to_string();
        let mut stmt = match self.conn.prepare(
            "SELECT f.description, SUM(fn.amount * de.gram_weight / 100.0) as contrib
             FROM diary_entries de
             JOIN food_nutrients fn ON fn.food_id = de.food_id AND fn.nutrient_id = ?2
             JOIN foods f ON f.id = de.food_id
             WHERE de.date = ?1 AND de.deleted_at IS NULL
             GROUP BY de.food_id
             HAVING contrib > 0
             ORDER BY contrib DESC",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };

        let rows = stmt.query_map(params![date_str, nutrient_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, f64>(1)?))
        });
        match rows {
            Ok(mapped) => mapped.filter_map(|r| r.ok()).collect(),
            Err(_) => Vec::new(),
        }
    }

    fn trend_dates(days: u32) -> Result<(String, String)> {
        let today = Local::now().date_naive();
        let start = today
            .checked_sub_signed(chrono::Duration::days(i64::from(days) - 1))
            .ok_or_else(|| anyhow::anyhow!("Trend range is too long"))?;
        Ok((start.to_string(), today.to_string()))
    }

    /// Retain logged dates even when an entry has no measurement.
    pub fn nutrient_days(&self, nutrient: i64, days: u32) -> Result<Vec<(NaiveDate, Option<f64>)>> {
        let (start, end) = Self::trend_dates(days)?;
        let mut stmt = self.conn.prepare(
            "SELECT d.date, CASE WHEN COUNT(n.amount) = COUNT(*)
                         THEN SUM(n.amount * d.gram_weight / 100.0) END
             FROM diary_entries d
             LEFT JOIN food_nutrients n ON n.food_id = d.food_id AND n.nutrient_id = ?3
             WHERE d.date BETWEEN ?1 AND ?2 AND d.deleted_at IS NULL
             GROUP BY d.date ORDER BY d.date",
        )?;
        let rows = stmt.query_map(params![start, end, nutrient], |row| {
            let date: String = row.get(0)?;
            Ok((
                date.parse().map_err(|_| rusqlite::Error::InvalidQuery)?,
                row.get(1)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn daily_calories(&self, days: u32) -> Result<Vec<(NaiveDate, f64)>> {
        self.daily_nutrient_trend(ENERGY_KCAL, days)
    }

    /// Leave a gap in the chart for incomplete days.
    pub fn daily_nutrient_trend(
        &self,
        nutrient_id: i64,
        days: u32,
    ) -> Result<Vec<(NaiveDate, f64)>> {
        Ok(self
            .nutrient_days(nutrient_id, days)?
            .into_iter()
            .filter_map(|(date, amount)| amount.map(|value| (date, value)))
            .collect())
    }

    // ── Custom Foods ─────────────────────────────────────

    /// Create a custom food and return its ID.
    pub fn create_custom_food(
        &self,
        description: &str,
        calories: f64,
        protein: f64,
        carbs: f64,
        fat: f64,
    ) -> Result<i64> {
        self.insert_custom_food(
            description,
            [
                Some(calories),
                Some(protein),
                Some(carbs),
                Some(fat),
                None,
                None,
                None,
            ],
            None,
        )
    }

    /// Return the next available negative food id. Both custom foods
    /// and recipes live in the foods table with negative ids; each
    /// new row must be strictly less than every existing negative id,
    /// regardless of is_custom / is_recipe (CSV-imported foods have a
    /// band of their own, see [`IMPORTED_FOOD_ID_TOP`]).
    fn next_negative_food_id(&self) -> i64 {
        next_local_food_id(&self.conn)
    }

    /// Make sure the core macro nutrient rows exist in the `nutrients`
    /// table so `food_nutrients` FK inserts succeed even when the user
    /// hasn't imported a USDA database yet (e.g. pure-CLI users).
    pub(crate) fn ensure_core_macro_nutrients(&self) -> Result<()> {
        let rows = [
            (ENERGY_KCAL, "Energy", "KCAL"),
            (PROTEIN, "Protein", "G"),
            (CARBOHYDRATE, "Carbohydrate, by difference", "G"),
            (TOTAL_FAT, "Total lipid (fat)", "G"),
            (FIBER, "Fiber, total dietary", "G"),
            (SUGAR, "Sugars, total including NLEA", "G"),
            (SODIUM, "Sodium, Na", "MG"),
        ];
        for (id, name, unit) in &rows {
            self.conn.execute(
                "INSERT OR IGNORE INTO nutrients (id, name, unit) VALUES (?1, ?2, ?3)",
                params![id, name, unit],
            )?;
        }
        Ok(())
    }

    /// Nutrients per 100g in the order of the form. A blank label field
    /// stays unknown. An explicit zero is a measurement.
    pub fn insert_custom_food(
        &self,
        description: &str,
        nutrients: [Option<f64>; 7],
        serving: Option<(&str, f64)>,
    ) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        self.ensure_core_macro_nutrients()?;
        let id = self.next_negative_food_id();
        tx.execute(
            "INSERT INTO foods (id, description, is_custom, created_at) VALUES (?1, ?2, 1, ?3)",
            params![id, description, Utc::now().to_rfc3339()],
        )?;
        let ids = [
            ENERGY_KCAL,
            PROTEIN,
            CARBOHYDRATE,
            TOTAL_FAT,
            FIBER,
            SUGAR,
            SODIUM,
        ];
        for (nid, value) in ids.into_iter().zip(nutrients) {
            if let Some(amount) = value {
                anyhow::ensure!(
                    amount.is_finite() && amount >= 0.0,
                    "Invalid nutrient amount"
                );
                tx.execute(
                    "INSERT INTO food_nutrients (food_id, nutrient_id, amount) VALUES (?1, ?2, ?3)",
                    params![id, nid, amount],
                )?;
            }
        }
        let (qty, unit, grams, label) = match serving {
            Some((name, grams)) => (1, name, grams, name),
            None => (100, "g", 100.0, "100g"),
        };
        anyhow::ensure!(grams.is_finite() && grams > 0.0, "Invalid serving weight");
        tx.execute(
            "INSERT INTO food_portions (food_id, amount, unit, gram_weight, description)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, qty, unit, grams, label],
        )?;
        self.fts_insert(id, description, None)?;
        tx.commit()?;
        Ok(id)
    }

    /// Retire a custom food from the picker. Existing entries still need
    /// its name, portions and nutrients, including in exports and recipes.
    pub fn delete_custom_food(&self, food_id: i64) -> Result<bool> {
        self.retire_food(food_id, false)
    }

    pub fn delete_recipe(&self, food_id: i64) -> Result<bool> {
        self.retire_food(food_id, true)
    }

    fn retire_food(&self, food_id: i64, recipe: bool) -> Result<bool> {
        let tx = self.conn.unchecked_transaction()?;
        let deleted = tx.execute(
            "UPDATE foods
             SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1 AND deleted_at IS NULL AND
                 ((?2 AND is_recipe = 1) OR (NOT ?2 AND is_custom = 1))",
            params![food_id, recipe],
        )? != 0;
        if deleted {
            tx.execute("DELETE FROM foods_fts WHERE rowid = ?1", [food_id])?;
        }
        tx.commit()?;
        Ok(deleted)
    }

    // ── Recipes ──────────────────────────────────────────

    /// Create a recipe from ingredients. Returns the recipe's food ID.
    pub fn create_recipe(
        &self,
        name: &str,
        ingredients: &[(i64, f64)], // (food_id, gram_weight)
        servings: f64,
    ) -> Result<i64> {
        self.create_recipe_with_portion(name, ingredients, servings, None, None)
    }

    pub(crate) fn create_recipe_with_portion(
        &self,
        name: &str,
        ingredients: &[(i64, f64)],
        servings: f64,
        serving_label: Option<&str>,
        serving_grams: Option<f64>,
    ) -> Result<i64> {
        anyhow::ensure!(!ingredients.is_empty(), "A recipe needs an ingredient");
        anyhow::ensure!(
            servings.is_finite() && servings > 0.0,
            "Invalid serving count"
        );
        let tx = self.conn.unchecked_transaction()?;
        self.ensure_core_macro_nutrients()?;
        let recipe_id = self.next_negative_food_id();
        tx.execute(
            "INSERT INTO foods (id, description, is_custom, is_recipe, created_at) VALUES (?1, ?2, 0, 1, ?3)",
            params![recipe_id, name, Utc::now().to_rfc3339()],
        )?;
        let mut seen = std::collections::HashSet::new();
        for (i, &(food_id, grams)) in ingredients.iter().enumerate() {
            anyhow::ensure!(
                grams.is_finite() && grams > 0.0,
                "Invalid ingredient weight"
            );
            anyhow::ensure!(
                seen.insert(food_id),
                "Combine repeated weights for food {food_id}"
            );
            anyhow::ensure!(food_id != recipe_id, "A recipe cannot contain itself");
            tx.execute(
                "INSERT INTO recipe_ingredients (recipe_id, food_id, gram_weight, sort_order) VALUES (?1, ?2, ?3, ?4)",
                params![recipe_id, food_id, grams, i as i32],
            )?;
        }

        let total_grams: f64 = ingredients.iter().map(|(_, g)| g).sum();
        let per_serving_grams = total_grams / servings;
        anyhow::ensure!(
            per_serving_grams.is_finite() && per_serving_grams > 0.0,
            "Invalid recipe weight"
        );
        // Only report a nutrient when all ingredients provide a value.
        // Weighting a partial sum as a complete serving would understate it.
        tx.execute(
            "INSERT INTO food_nutrients (food_id, nutrient_id, amount)
             SELECT ?1, n.nutrient_id, SUM(n.amount * (i.gram_weight / ?2))
             FROM recipe_ingredients i JOIN food_nutrients n ON n.food_id = i.food_id
             WHERE i.recipe_id = ?1
             GROUP BY n.nutrient_id HAVING COUNT(*) = ?3",
            params![recipe_id, total_grams, ingredients.len() as i64],
        )?;
        let grams = serving_grams.unwrap_or(per_serving_grams);
        let unit = serving_label.unwrap_or("serving");
        let label = serving_label.unwrap_or("1 serving");
        anyhow::ensure!(
            grams.is_finite() && grams > 0.0,
            "Invalid recipe serving weight"
        );
        tx.execute(
            "INSERT INTO food_portions (food_id, amount, unit, gram_weight, description)
             VALUES (?1, 1, ?2, ?3, ?4)",
            params![recipe_id, unit, grams, label],
        )?;
        self.fts_insert(recipe_id, name, None)?;
        tx.commit()?;
        Ok(recipe_id)
    }

    // ── Water Tracking ────────────────────────────────────

    /// Record exactly which pours were replaced, including a partial last cup.
    pub fn change_water(&self, date: NaiveDate, delta: i32) -> Result<WaterChange> {
        let tx = self.conn.unchecked_transaction()?;
        let mut change = WaterChange {
            date,
            removed: Vec::new(),
            added: None,
        };
        let mut remaining = delta;
        while remaining < 0 {
            let id: i64 = tx.query_row(
                "SELECT id FROM water_log WHERE date=?1 AND deleted_at IS NULL ORDER BY id DESC LIMIT 1",
                [date.to_string()], |r| r.get(0),
            )?;
            let amount = self
                .undo_last_water(date)?
                .ok_or_else(|| anyhow::anyhow!("Water changed"))?;
            change.removed.push(id);
            remaining += amount;
        }
        if remaining > 0 {
            change.added = Some(self.log_water(date, remaining)?);
        }
        tx.commit()?;
        Ok(change)
    }

    pub fn undo_water_change(&self, change: &WaterChange) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        if let Some(id) = change.added {
            let count = tx.execute(
                "UPDATE water_log SET deleted_at=CURRENT_TIMESTAMP WHERE id=?1 AND date=?2 AND deleted_at IS NULL",
                params![id, change.date.to_string()],
            )?;
            anyhow::ensure!(count == 1, "Water entry already changed");
        }
        for id in &change.removed {
            let count = tx.execute(
                "UPDATE water_log SET deleted_at=NULL WHERE id=?1 AND date=?2 AND deleted_at IS NOT NULL",
                params![id, change.date.to_string()],
            )?;
            anyhow::ensure!(count == 1, "Water entry already changed");
        }
        tx.commit()?;
        Ok(())
    }

    /// Log water intake (amount in ml).
    pub fn log_water(&self, date: NaiveDate, amount_ml: i32) -> Result<i64> {
        let now = Utc::now().to_rfc3339();
        let date_str = date.format("%Y-%m-%d").to_string();
        self.conn.execute(
            "INSERT INTO water_log (date, amount_ml, created_at) VALUES (?1, ?2, ?3)",
            params![date_str, amount_ml, now],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Get total water intake for a date (in ml).
    pub fn daily_water(&self, date: NaiveDate) -> i32 {
        let date_str = date.format("%Y-%m-%d").to_string();
        self.conn
            .query_row(
                "SELECT COALESCE(SUM(amount_ml), 0) FROM water_log
                 WHERE date = ?1 AND deleted_at IS NULL",
                params![date_str],
                |row| row.get(0),
            )
            .unwrap_or(0)
    }

    /// Remove the last water entry for a date (for undo).
    pub fn undo_last_water(&self, date: NaiveDate) -> Result<Option<i32>> {
        let date_str = date.format("%Y-%m-%d").to_string();
        let result = self.conn.query_row(
            "SELECT id, amount_ml FROM water_log
             WHERE date = ?1 AND deleted_at IS NULL
             ORDER BY id DESC LIMIT 1",
            params![date_str],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i32>(1)?)),
        );
        match result {
            Ok((id, amount)) => {
                self.conn.execute(
                    "UPDATE water_log
                     SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                     WHERE id = ?1",
                    params![id],
                )?;
                Ok(Some(amount))
            }
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Get water entries for the last N days (for trends).
    pub fn daily_water_trend(&self, days: u32) -> Result<Vec<(NaiveDate, i32)>> {
        let (start, end) = Self::trend_dates(days)?;
        let mut stmt = self.conn.prepare(
            "SELECT date, SUM(amount_ml) FROM water_log
             WHERE date BETWEEN ?1 AND ?2 AND deleted_at IS NULL
             GROUP BY date ORDER BY date",
        )?;
        let rows = stmt
            .query_map(params![start, end], |row| {
                let date_str: String = row.get(0)?;
                let ml: i32 = row.get(1)?;
                Ok((
                    date_str
                        .parse::<NaiveDate>()
                        .unwrap_or(Local::now().date_naive()),
                    ml,
                ))
            })?
            .filter_map(|r| r.ok())
            .collect();
        Ok(rows)
    }

    // ── Weight Tracking ──────────────────────────────────

    /// Log or update weight for a date.
    pub fn log_weight(&self, date: NaiveDate, weight: f64, note: Option<&str>) -> Result<()> {
        let date_str = date.format("%Y-%m-%d").to_string();
        self.conn.execute(
            "INSERT OR REPLACE INTO weight_log (date, weight, note) VALUES (?1, ?2, ?3)",
            params![date_str, weight, note],
        )?;
        Ok(())
    }

    /// Update only the reading, leaving any current note intact.
    pub(crate) fn set_weight_value(&self, date: NaiveDate, kg: f64) -> Result<()> {
        // The TUI edits only weight. Keep a CLI note on a live row, without
        // reviving an old note when logging after a deletion.
        self.conn.execute(
            "INSERT INTO weight_log (date, weight) VALUES (?1, ?2)
             ON CONFLICT(date) DO UPDATE SET weight = excluded.weight,
                 note = CASE WHEN deleted_at IS NULL THEN note END, deleted_at = NULL",
            params![date.to_string(), kg],
        )?;
        Ok(())
    }

    /// Soft-delete the weight entry for a date.
    pub fn delete_weight(&self, date: NaiveDate) -> Result<()> {
        let date_str = date.format("%Y-%m-%d").to_string();
        self.conn.execute(
            "UPDATE weight_log
             SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE date = ?1 AND deleted_at IS NULL",
            params![date_str],
        )?;
        Ok(())
    }

    /// Log sleep hours for a date (upserts). Re-logging a previously
    /// soft-deleted row clears `deleted_at`, mirroring the diary
    /// note flow.
    pub fn log_sleep(&self, date: NaiveDate, hours: f64) -> Result<()> {
        let date_str = date.format("%Y-%m-%d").to_string();
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO sleep_log (date, hours, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(date) DO UPDATE
               SET hours = ?2, updated_at = ?3, deleted_at = NULL",
            params![date_str, hours, now],
        )?;
        Ok(())
    }

    /// Soft-delete the sleep entry for a date. Matches the row-level
    /// soft-delete convention used elsewhere (sets `deleted_at`); a
    /// later log_sleep on the same date un-deletes via the upsert.
    pub fn delete_sleep(&self, date: NaiveDate) -> Result<()> {
        let date_str = date.format("%Y-%m-%d").to_string();
        self.conn.execute(
            "UPDATE sleep_log
             SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
                 updated_at = ?2
             WHERE date = ?1 AND deleted_at IS NULL",
            params![date_str, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// Get sleep hours for a specific date, or None if not logged.
    pub fn get_sleep(&self, date: NaiveDate) -> Option<f64> {
        let date_str = date.format("%Y-%m-%d").to_string();
        self.conn
            .query_row(
                "SELECT hours FROM sleep_log WHERE date = ?1 AND deleted_at IS NULL",
                params![date_str],
                |row| row.get(0),
            )
            .ok()
    }

    /// Save a daily note (upserts). Pass empty string to delete.
    pub fn save_note(&self, date: NaiveDate, note: &str) -> Result<()> {
        let date_str = date.format("%Y-%m-%d").to_string();
        if note.trim().is_empty() {
            self.conn.execute(
                "UPDATE daily_notes
                 SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                 WHERE date = ?1",
                params![date_str],
            )?;
        } else {
            let now = Utc::now().to_rfc3339();
            // On conflict, clear deleted_at too — writing a new note to
            // a previously-deleted row un-deletes it.
            self.conn.execute(
                "INSERT INTO daily_notes (date, note, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(date) DO UPDATE
                   SET note = ?2, updated_at = ?3, deleted_at = NULL",
                params![date_str, note, now],
            )?;
        }
        Ok(())
    }

    /// Get the daily note for a date, or None if none exists.
    pub fn get_note(&self, date: NaiveDate) -> Option<String> {
        let date_str = date.format("%Y-%m-%d").to_string();
        self.conn
            .query_row(
                "SELECT note FROM daily_notes WHERE date = ?1 AND deleted_at IS NULL",
                params![date_str],
                |row| row.get(0),
            )
            .ok()
    }

    /// Get weight for a specific date, or None if not logged.
    pub fn get_weight(&self, date: NaiveDate) -> Option<f64> {
        let date_str = date.format("%Y-%m-%d").to_string();
        self.conn
            .query_row(
                "SELECT weight FROM weight_log WHERE date = ?1 AND deleted_at IS NULL",
                params![date_str],
                |row| row.get(0),
            )
            .ok()
    }

    /// Get the most recent weight entry (any date), or None if never logged.
    /// Returns (date, weight_kg).
    pub fn latest_weight(&self) -> Option<(NaiveDate, f64)> {
        self.conn
            .query_row(
                "SELECT date, weight FROM weight_log
                 WHERE deleted_at IS NULL
                 ORDER BY date DESC LIMIT 1",
                [],
                |row| {
                    let date_str: String = row.get(0)?;
                    let weight: f64 = row.get(1)?;
                    Ok((date_str, weight))
                },
            )
            .ok()
            .and_then(|(ds, w)| ds.parse::<NaiveDate>().ok().map(|d| (d, w)))
    }

    /// Get the most recent body-fat entry (any date), or None if never
    /// logged. Returns (date, body_fat_pct).
    pub fn latest_body_fat(&self) -> Option<(NaiveDate, f64)> {
        self.conn
            .query_row(
                "SELECT date, body_fat_pct FROM body_fat_log
                 WHERE deleted_at IS NULL
                 ORDER BY date DESC LIMIT 1",
                [],
                |row| {
                    let date_str: String = row.get(0)?;
                    let pct: f64 = row.get(1)?;
                    Ok((date_str, pct))
                },
            )
            .ok()
            .and_then(|(ds, w)| ds.parse::<NaiveDate>().ok().map(|d| (d, w)))
    }

    // ── Body-fat Tracking ────────────────────────────────

    /// Log or update a body-fat percentage for a date.
    pub fn log_body_fat(
        &self,
        date: NaiveDate,
        body_fat_pct: f64,
        note: Option<&str>,
    ) -> Result<()> {
        let date_str = date.format("%Y-%m-%d").to_string();
        self.conn.execute(
            "INSERT OR REPLACE INTO body_fat_log (date, body_fat_pct, note) VALUES (?1, ?2, ?3)",
            params![date_str, body_fat_pct, note],
        )?;
        Ok(())
    }

    /// Soft-delete the body-fat entry for a date.
    pub fn delete_body_fat(&self, date: NaiveDate) -> Result<()> {
        let date_str = date.format("%Y-%m-%d").to_string();
        self.conn.execute(
            "UPDATE body_fat_log
             SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE date = ?1 AND deleted_at IS NULL",
            params![date_str],
        )?;
        Ok(())
    }

    /// Get the body-fat entry for a specific date, or `None` if absent.
    pub fn get_body_fat(&self, date: NaiveDate) -> Option<f64> {
        let date_str = date.format("%Y-%m-%d").to_string();
        self.conn
            .query_row(
                "SELECT body_fat_pct FROM body_fat_log WHERE date = ?1 AND deleted_at IS NULL",
                params![date_str],
                |row| row.get(0),
            )
            .ok()
    }

    /// Most recent body-fat entry on or before `date`. Returns
    /// (entry_date, body_fat_pct, write_date_local). The write date is
    /// parsed from `updated_at` and converted to local time so the UI
    /// can honestly tell whether the row was touched "today" in the
    /// user's own timezone.
    pub fn latest_body_fat_on_or_before(
        &self,
        date: NaiveDate,
    ) -> Option<(NaiveDate, f64, NaiveDate)> {
        let date_str = date.format("%Y-%m-%d").to_string();
        self.conn
            .query_row(
                "SELECT date, body_fat_pct, updated_at FROM body_fat_log
                 WHERE date <= ?1 AND deleted_at IS NULL
                 ORDER BY date DESC LIMIT 1",
                params![date_str],
                |row| {
                    let date_str: String = row.get(0)?;
                    let pct: f64 = row.get(1)?;
                    let updated_at: String = row.get(2)?;
                    Ok((date_str, pct, updated_at))
                },
            )
            .ok()
            .and_then(|(ds, pct, ua)| {
                let entry_date = ds.parse::<NaiveDate>().ok()?;
                let written_on = ua
                    .parse::<chrono::DateTime<chrono::Utc>>()
                    .map(|dt| dt.with_timezone(&chrono::Local).date_naive())
                    .unwrap_or(entry_date);
                Some((entry_date, pct, written_on))
            })
    }

    /// Get the most recent weight entry on or before `date`. Used by the
    /// diary summary to carry a weight forward when no entry has been
    /// logged for the currently-viewed day. Returns (date the weight
    /// applies to, weight_kg, date the row was last written). The
    /// write date is parsed from `updated_at` and lets the UI tell when
    /// the user actually touched the row (vs. the applies-to date).
    pub fn latest_weight_on_or_before(
        &self,
        date: NaiveDate,
    ) -> Option<(NaiveDate, f64, NaiveDate)> {
        let date_str = date.format("%Y-%m-%d").to_string();
        self.conn
            .query_row(
                "SELECT date, weight, updated_at FROM weight_log
                 WHERE date <= ?1 AND deleted_at IS NULL
                 ORDER BY date DESC LIMIT 1",
                params![date_str],
                |row| {
                    let date_str: String = row.get(0)?;
                    let weight: f64 = row.get(1)?;
                    let updated_at: String = row.get(2)?;
                    Ok((date_str, weight, updated_at))
                },
            )
            .ok()
            .and_then(|(ds, w, ua)| {
                let entry_date = ds.parse::<NaiveDate>().ok()?;
                // `updated_at` is stored as UTC ISO-8601 by the trigger.
                // Convert to the user's local timezone before taking
                // `date_naive` — otherwise an entry written late in the
                // user's day could look like it was written "tomorrow"
                // because the UTC date has rolled over.
                let written_on = ua
                    .parse::<chrono::DateTime<chrono::Utc>>()
                    .map(|dt| dt.with_timezone(&chrono::Local).date_naive())
                    .unwrap_or(entry_date);
                Some((entry_date, w, written_on))
            })
    }

    /// Get dates that have diary entries within a date range.
    pub fn dates_with_entries(&self, start: NaiveDate, end: NaiveDate) -> Vec<NaiveDate> {
        let start_str = start.format("%Y-%m-%d").to_string();
        let end_str = end.format("%Y-%m-%d").to_string();
        let mut stmt = self
            .conn
            .prepare(
                "SELECT DISTINCT date FROM diary_entries
             WHERE date >= ?1 AND date <= ?2 AND deleted_at IS NULL
             ORDER BY date",
            )
            .unwrap();
        stmt.query_map(params![start_str, end_str], |row| {
            let s: String = row.get(0)?;
            Ok(NaiveDate::parse_from_str(&s, "%Y-%m-%d").unwrap())
        })
        .unwrap()
        .filter_map(|r| r.ok())
        .collect()
    }

    /// Get weight entries for the last N days.
    pub fn weight_entries(&self, days: u32) -> Result<Vec<(NaiveDate, f64)>> {
        let (start, end) = Self::trend_dates(days)?;

        let mut stmt = self.conn.prepare(
            "SELECT date, weight FROM weight_log
             WHERE date BETWEEN ?1 AND ?2 AND deleted_at IS NULL
             ORDER BY date",
        )?;

        let rows = stmt
            .query_map(params![start, end], |row| {
                let date_str: String = row.get(0)?;
                let weight: f64 = row.get(1)?;
                Ok((
                    date_str
                        .parse::<NaiveDate>()
                        .unwrap_or(Local::now().date_naive()),
                    weight,
                ))
            })?
            .filter_map(|r| r.ok())
            .collect();

        Ok(rows)
    }

    /// Get sleep entries (date, hours) for the last N days.
    pub fn sleep_entries(&self, days: u32) -> Result<Vec<(NaiveDate, f64)>> {
        let (start, end) = Self::trend_dates(days)?;

        let mut stmt = self.conn.prepare(
            "SELECT date, hours FROM sleep_log
             WHERE date BETWEEN ?1 AND ?2 AND deleted_at IS NULL
             ORDER BY date",
        )?;

        let rows = stmt
            .query_map(params![start, end], |row| {
                let date_str: String = row.get(0)?;
                let hours: f64 = row.get(1)?;
                Ok((
                    date_str
                        .parse::<NaiveDate>()
                        .unwrap_or(Local::now().date_naive()),
                    hours,
                ))
            })?
            .filter_map(|r| r.ok())
            .collect();

        Ok(rows)
    }

    /// Get body-fat entries (date, body_fat_pct) for the last N days.
    pub fn body_fat_entries(&self, days: u32) -> Result<Vec<(NaiveDate, f64)>> {
        let cutoff = (Local::now().date_naive() - chrono::Duration::days(days as i64))
            .format("%Y-%m-%d")
            .to_string();

        let mut stmt = self.conn.prepare(
            "SELECT date, body_fat_pct FROM body_fat_log
             WHERE date >= ?1 AND deleted_at IS NULL
             ORDER BY date",
        )?;

        let rows = stmt
            .query_map(params![cutoff], |row| {
                let date_str: String = row.get(0)?;
                let pct: f64 = row.get(1)?;
                Ok((
                    date_str
                        .parse::<NaiveDate>()
                        .unwrap_or(Local::now().date_naive()),
                    pct,
                ))
            })?
            .filter_map(|r| r.ok())
            .collect();

        Ok(rows)
    }

    // ── App Settings (generic KV) ────────────────────────

    /// Read a raw string setting. Returns `None` if the key isn't set.
    pub fn get_setting(&self, key: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1 AND deleted_at IS NULL",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .ok()
    }

    /// Write a raw string setting. Overwrites any existing value.
    /// On conflict, clears deleted_at so soft-deleted rows are resurrected.
    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE
               SET value = excluded.value, deleted_at = NULL",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn delete_setting(&self, key: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE app_settings
                SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
              WHERE key = ?1",
            params![key],
        )?;
        Ok(())
    }

    /// Read a bool setting. Returns `default` if missing or malformed.
    pub fn get_setting_bool(&self, key: &str, default: bool) -> bool {
        match self.get_setting(key).as_deref() {
            Some("true") => true,
            Some("false") => false,
            _ => default,
        }
    }

    pub fn set_setting_bool(&self, key: &str, value: bool) -> Result<()> {
        self.set_setting(key, if value { "true" } else { "false" })
    }

    /// Read an i64 setting. Returns `default` if missing or malformed.
    pub fn get_setting_i64(&self, key: &str, default: i64) -> i64 {
        self.get_setting(key)
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(default)
    }

    /// Return every app_setting as (key, value) pairs, ordered by key.
    pub fn all_settings(&self) -> Result<Vec<(String, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT key, value FROM app_settings WHERE deleted_at IS NULL ORDER BY key")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(rows)
    }

    pub fn set_setting_i64(&self, key: &str, value: i64) -> Result<()> {
        self.set_setting(key, &value.to_string())
    }

    // ── User Profile ─────────────────────────────────────

    /// Get or create the user profile.
    pub fn get_profile(&self) -> Result<UserProfile> {
        let result = self.conn.query_row(
            "SELECT age, sex, height_cm, weight_kg, activity_level, calorie_target, protein_pct, carbs_pct, fat_pct, nutrition_mode, additional_activity_kcal, weight_goal_kg_per_week, tef_enabled
             FROM user_profile WHERE id = 1 AND deleted_at IS NULL",
            [],
            |row| {
                Ok(UserProfile {
                    age: row.get(0)?,
                    sex: row.get(1)?,
                    height_cm: row.get(2)?,
                    weight_kg: row.get(3)?,
                    activity_level: row.get(4)?,
                    calorie_target: row.get(5)?,
                    protein_pct: row.get::<_, Option<i32>>(6)?.unwrap_or(30),
                    carbs_pct: row.get::<_, Option<i32>>(7)?.unwrap_or(40),
                    fat_pct: row.get::<_, Option<i32>>(8)?.unwrap_or(30),
                    nutrition_mode: row.get::<_, Option<String>>(9)?.unwrap_or_else(|| "macros".to_string()),
                    additional_activity_kcal: row.get(10)?,
                    weight_goal_kg_per_week: row.get(11)?,
                    tef_enabled: row.get::<_, Option<i64>>(12)?.unwrap_or(0) != 0,
                })
            },
        );
        match result {
            Ok(p) => Ok(p),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(UserProfile::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Save user profile.
    pub fn save_profile(&self, profile: &UserProfile) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT OR REPLACE INTO user_profile (id, age, sex, height_cm, weight_kg, activity_level, calorie_target, protein_pct, carbs_pct, fat_pct, nutrition_mode, additional_activity_kcal, weight_goal_kg_per_week, tef_enabled, updated_at)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                profile.age,
                profile.sex,
                profile.height_cm,
                profile.weight_kg,
                profile.activity_level,
                profile.calorie_target,
                profile.protein_pct,
                profile.carbs_pct,
                profile.fat_pct,
                profile.nutrition_mode,
                profile.additional_activity_kcal,
                profile.weight_goal_kg_per_week,
                if profile.tef_enabled { 1i64 } else { 0i64 },
                now,
            ],
        )?;
        Ok(())
    }

    /// Get the food count.
    pub fn food_count(&self) -> i64 {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM foods WHERE deleted_at IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0)
    }

    // ── Food Sources ─────────────────────────────────────

    /// Get or create a food source, returning its ID.
    pub fn get_or_create_source(
        &self,
        code: &str,
        name: &str,
        version: Option<&str>,
    ) -> Result<i64> {
        let now = chrono::Local::now().to_rfc3339();
        self.conn.execute(
            "INSERT OR IGNORE INTO food_sources (code, name, version, imported_at) VALUES (?1, ?2, ?3, ?4)",
            params![code, name, version, now],
        )?;
        let id = self.conn.query_row(
            "SELECT id FROM food_sources WHERE code = ?1",
            params![code],
            |row| row.get(0),
        )?;
        Ok(id)
    }

    /// List all food sources with counts.
    pub fn list_sources(&self) -> Result<Vec<(String, String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.code, s.name, COUNT(f.id) FROM food_sources s LEFT JOIN foods f ON f.source_id = s.id GROUP BY s.id ORDER BY s.code"
        )?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(rows)
    }

    /// Check if a specific source has been imported.
    pub fn has_source(&self, code: &str) -> bool {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM food_sources s JOIN foods f ON f.source_id = s.id WHERE s.code = ?1",
                params![code],
                |row| row.get::<_, i64>(0),
            )
            .unwrap_or(0) > 0
    }

    /// Get all foods with metadata (id, description, brand).
    pub fn all_foods_with_metadata(&self) -> Result<Vec<(i64, String, Option<String>)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, description, brand FROM foods ORDER BY description")?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(rows)
    }

    pub fn search_foods(&self, query: &str, limit: usize) -> Vec<(i64, String, Option<String>)> {
        const SEARCH_POOL: i64 = 500;
        const NAME_POOL: i64 = 20;
        // Binds: ?3 the first word, ?5 its ies plural or NULL.
        const SEARCH_ORDER: &str = "
            CASE WHEN f.id < 0 THEN 0
                 WHEN s.code = 'sr_legacy' THEN 1
                 WHEN s.code = 'fndds' THEN 2
                 WHEN s.code = 'branded' THEN 3
                 ELSE 4 END,
            CASE
              WHEN lower(substr(f.description, 1, instr(f.description || ',', ',') - 1))
                   IN (?3, ?3 || 's', ?3 || 'es', ?5) THEN 0
              WHEN lower(f.description) LIKE ?3 || ' %'
                OR lower(f.description) LIKE ?3 || 's %'
                OR lower(f.description) LIKE ?3 || 'es %'
                OR lower(f.description) LIKE ?5 || ' %' THEN 1
              WHEN lower(f.description) LIKE ?3 || '%' THEN 2
              ELSE 3
            END,
            length(f.description)";
        let trimmed = query.trim();
        if trimmed.len() < 2 || limit == 0 {
            return Vec::new();
        }
        let terms: Vec<String> = trimmed
            .split(|c: char| c.is_whitespace() || matches!(c, '-' | '‐' | '‑' | '–'))
            .map(|t| {
                t.chars()
                    .filter(|c| c.is_alphanumeric() || *c == '\'')
                    .collect::<String>()
                    .to_ascii_lowercase()
            })
            .filter(|t| t.chars().any(char::is_alphanumeric))
            .collect();
        if terms.is_empty() {
            return Vec::new();
        }
        let first_word = terms[0]
            .split('\'')
            .find(|s| !s.is_empty())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let ies_plural = first_word.strip_suffix('y').map(|s| format!("{s}ies"));
        let row_to_hit = |row: &rusqlite::Row| -> rusqlite::Result<(i64, String, Option<String>)> {
            let brand: Option<String> = row.get(2)?;
            Ok((row.get(0)?, row.get(1)?, brand.filter(|b| !b.is_empty())))
        };
        // A lone short prefix is faster with LIKE. Multi-word queries
        // need the index to match words in a different order.
        if terms.len() > 1 || terms[0].len() >= 3 {
            // Only the last word is still being typed. Expanding every
            // word as a prefix made "oat milk" find oatmeal baby cereal.
            // Bare, FTS5 reads an apostrophe, or an upper-case AND, OR or
            // NOT, as query syntax; the query failed and fell through to
            // the LIKE scan below, which matches only from the start.
            // FTS5 only reads whitespace as AND between plain phrases,
            // not next to a bracketed group, so the AND is spelled out.
            let fts_query = terms
                .iter()
                .enumerate()
                .map(|(i, term)| {
                    let prefix = i + 1 == terms.len();
                    let mut phrases = Vec::new();
                    for word in crate::search::word_forms(term) {
                        if prefix && word == *term {
                            phrases.push(format!("\"{word}\"*"));
                        } else if !prefix || !word.starts_with(term) {
                            phrases.push(format!("\"{word}\""));
                        }
                    }
                    format!("({})", phrases.join(" OR "))
                })
                .collect::<Vec<_>>()
                .join(" AND ");
            let name_words = crate::search::word_forms(&first_word);
            let name_query = format!(
                "{{description}} : ({}) AND {fts_query}",
                name_words
                    .iter()
                    .map(|w| format!("^\"{w}\""))
                    .collect::<Vec<_>>()
                    .join(" OR ")
            );
            let sql = format!(
                "WITH low AS MATERIALIZED (
                   SELECT rowid AS id, rank AS bm25 FROM foods_fts
                   WHERE foods_fts MATCH ?1 ORDER BY rowid LIMIT ?4
                 ),
                 hits AS (
                   SELECT id, min(bm25) AS bm25 FROM (
                     SELECT * FROM low
                     UNION ALL
                     SELECT * FROM (
                       SELECT rowid AS id, rank AS bm25 FROM foods_fts
                       WHERE foods_fts MATCH ?1 AND rowid > (SELECT max(id) FROM low)
                       ORDER BY rank LIMIT ?4)
                     UNION ALL
                     SELECT * FROM (
                       SELECT rowid AS id, 0 AS bm25 FROM foods_fts
                       WHERE foods_fts MATCH ?6 AND rowid > (SELECT max(id) FROM low)
                       ORDER BY rowid LIMIT {NAME_POOL}))
                   GROUP BY id
                 )
                 SELECT f.id, f.description, f.brand
                 FROM hits
                 JOIN foods f ON f.id = hits.id
                 LEFT JOIN food_sources s ON s.id = f.source_id
                 WHERE f.deleted_at IS NULL
                 ORDER BY {SEARCH_ORDER}, hits.bm25, f.id
                 LIMIT ?2"
            );
            if let Ok(mut stmt) = self.conn.prepare_cached(&sql) {
                if let Ok(rows) = stmt.query_map(
                    params![
                        fts_query,
                        SEARCH_POOL * 2 + NAME_POOL,
                        first_word,
                        SEARCH_POOL,
                        ies_plural,
                        name_query
                    ],
                    row_to_hit,
                ) {
                    let mut results: Vec<_> = rows.filter_map(|r| r.ok()).collect();
                    if !results.is_empty() {
                        crate::search::prioritize_local(&mut results, &terms);
                        results.truncate(limit);
                        return results;
                    }
                }
            }
        }
        // Fallback for short queries or if FTS fails: LIKE, ranked the
        // same way over the SEARCH_POOL lowest-id matches (custom, SR
        // Legacy and FNDDS foods first, as above).
        let pattern = format!("{}%", trimmed);
        let sql = format!(
            "SELECT f.id, f.description, f.brand
             FROM (SELECT id FROM foods
                   WHERE description LIKE ?1 AND deleted_at IS NULL
                   ORDER BY id LIMIT ?4) hits
             JOIN foods f ON f.id = hits.id
             LEFT JOIN food_sources s ON s.id = f.source_id
             ORDER BY {SEARCH_ORDER}, f.id
             LIMIT ?2"
        );
        if let Ok(mut stmt) = self.conn.prepare_cached(&sql) {
            if let Ok(rows) = stmt.query_map(
                params![pattern, limit as i64, first_word, SEARCH_POOL, ies_plural],
                row_to_hit,
            ) {
                let results: Vec<_> = rows.filter_map(|r| r.ok()).collect();
                if !results.is_empty() {
                    return results;
                }
            }
        }
        Vec::new()
    }

    fn fts_insert(&self, id: i64, description: &str, brand: Option<&str>) -> Result<()> {
        self.conn.execute(
            "INSERT INTO foods_fts(rowid, description, brand) VALUES (?1, ?2, ?3)",
            params![id, description, brand.unwrap_or("")],
        )?;
        Ok(())
    }

    /// Rebuild the full FTS index.
    pub fn rebuild_fts_index(&self) -> Result<()> {
        Self::rebuild_fts(&self.conn)
    }

    // ── Custom Nutrient Targets ──

    /// Get custom target for a nutrient, if set. Returns (rda, ul).
    pub fn get_custom_target(&self, nutrient_id: i64) -> Option<(Option<f64>, Option<f64>)> {
        if nutrient_id == WATER_METRIC_ID {
            return self
                .get_setting("water_target_ml")?
                .parse::<i32>()
                .ok()
                .filter(|ml| *ml > 0)
                .map(|ml| (Some(f64::from(ml)), None));
        }
        self.conn
            .query_row(
                "SELECT rda, ul FROM nutrient_targets
                 WHERE nutrient_id = ?1 AND deleted_at IS NULL",
                [nutrient_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .ok()
    }

    /// Set custom target for a nutrient.
    pub fn set_custom_target(&self, nutrient_id: i64, rda: Option<f64>, ul: Option<f64>) -> bool {
        if rda.is_none() && ul.is_none() {
            return self.delete_custom_target(nutrient_id);
        }
        if nutrient_id == WATER_METRIC_ID {
            return match (rda, ul) {
                (Some(ml), None) if ml.fract() == 0.0 && (1.0..=i32::MAX as f64).contains(&ml) => {
                    self.set_setting("water_target_ml", &ml.to_string()).is_ok()
                }
                _ => false,
            };
        }
        // On conflict, clear deleted_at so a previously-deleted target
        // can be re-set without resurrecting the tombstone.
        self.conn
            .execute(
                "INSERT INTO nutrient_targets (nutrient_id, rda, ul) VALUES (?1, ?2, ?3)
             ON CONFLICT(nutrient_id) DO UPDATE
               SET rda = ?2, ul = ?3, deleted_at = NULL",
                rusqlite::params![nutrient_id, rda, ul],
            )
            .is_ok()
    }

    /// Remove custom target for a nutrient (revert to default).
    pub fn delete_custom_target(&self, nutrient_id: i64) -> bool {
        if nutrient_id == WATER_METRIC_ID {
            return self.delete_setting("water_target_ml").is_ok();
        }
        self.conn
            .execute(
                "UPDATE nutrient_targets
             SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE nutrient_id = ?1",
                [nutrient_id],
            )
            .is_ok()
    }

    /// List every live custom target as (nutrient_id, rda, ul).
    #[allow(
        clippy::type_complexity,
        reason = "(nutrient_id, rda, ul) rows, as documented above"
    )]
    pub fn all_custom_targets(&self) -> Result<Vec<(i64, Option<f64>, Option<f64>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT nutrient_id, rda, ul FROM nutrient_targets
             WHERE deleted_at IS NULL ORDER BY nutrient_id",
        )?;
        let mut rows = Vec::new();
        // Water is stored in app_settings. Ignore legacy nutrient_targets
        // rows so a reset can never bring the old value back.
        if let Some((rda, ul)) = self.get_custom_target(WATER_METRIC_ID) {
            rows.push((WATER_METRIC_ID, rda, ul));
        }
        for row in stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? {
            let row = row?;
            if row.0 != WATER_METRIC_ID {
                rows.push(row);
            }
        }
        Ok(rows)
    }

    /// Remove all custom targets (revert all to defaults).
    pub fn delete_all_custom_targets(&self) -> bool {
        self.reset_targets().is_ok()
    }

    fn reset_targets(&self) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        self.delete_setting("water_target_ml")?;
        tx.execute(
            "UPDATE nutrient_targets
             SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE deleted_at IS NULL",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    // ── Activity Entries ─────────────────────────────────────

    /// Insert a new activity entry. Returns the new id.
    pub fn add_activity(
        &self,
        date: NaiveDate,
        name: &str,
        kcal: i32,
        included: bool,
    ) -> Result<i64> {
        self.add_activity_full(date, name, kcal, included, None, None)
    }

    pub fn add_activity_full(
        &self,
        date: NaiveDate,
        name: &str,
        kcal: i32,
        included: bool,
        activity_catalog_id: Option<i64>,
        duration_minutes: Option<i64>,
    ) -> Result<i64> {
        let next_sort: i32 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM activity_entries WHERE date = ?1",
                params![date.to_string()],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO activity_entries
                (date, name, kcal, included, sort_order, created_at,
                 activity_catalog_id, duration_minutes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                date.to_string(),
                name,
                kcal,
                if included { 1 } else { 0 },
                next_sort,
                now,
                activity_catalog_id,
                duration_minutes,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn delete_activity(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE activity_entries
             SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    /// Update name/kcal/included for an existing activity.
    pub fn update_activity(&self, id: i64, name: &str, kcal: i32, included: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE activity_entries
             SET name = ?1, kcal = ?2, included = ?3
             WHERE id = ?4",
            params![name, kcal, if included { 1 } else { 0 }, id],
        )?;
        Ok(())
    }

    pub fn set_activity_included(&self, id: i64, included: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE activity_entries SET included = ?1 WHERE id = ?2",
            params![if included { 1 } else { 0 }, id],
        )?;
        Ok(())
    }

    /// All activity entries for a date, ordered by sort_order.
    pub fn daily_activities(&self, date: NaiveDate) -> Vec<ActivityEntry> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, date, name, kcal, included, sort_order,
                    activity_catalog_id, duration_minutes
             FROM activity_entries
             WHERE date = ?1 AND deleted_at IS NULL
             ORDER BY sort_order, id",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![date.to_string()], |row| {
            let date_str: String = row.get(1)?;
            let date = NaiveDate::parse_from_str(&date_str, "%Y-%m-%d")
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
            let included_int: i64 = row.get(4)?;
            Ok(ActivityEntry {
                id: row.get(0)?,
                date,
                name: row.get(2)?,
                kcal: row.get(3)?,
                included: included_int != 0,
                sort_order: row.get(5)?,
                activity_catalog_id: row.get(6).ok(),
                duration_minutes: row.get(7).ok(),
            })
        })
        .map(|iter| iter.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    /// Sum of `kcal` for the day's *included* activity entries.
    pub fn daily_included_activity_kcal(&self, date: NaiveDate) -> i64 {
        self.conn
            .query_row(
                "SELECT COALESCE(SUM(kcal), 0) FROM activity_entries
                 WHERE date = ?1 AND included = 1 AND deleted_at IS NULL",
                params![date.to_string()],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }
}

/// A saved day shape the user can stamp onto any date.
#[derive(Debug, Clone)]
pub struct DayTemplate {
    pub id: i64,
    pub name: String,
    /// Applied automatically to days that have never been templated.
    pub is_default: bool,
    /// Live entries in the template — shown in the picker so an empty
    /// template is obvious before it gets applied.
    pub entry_count: usize,
}

/// A single logged activity (e.g., "Running 30 min — 300 kcal").
#[derive(Debug, Clone)]
pub struct ActivityEntry {
    pub id: i64,
    pub date: NaiveDate,
    pub name: String,
    pub kcal: i32,
    pub included: bool,
    pub sort_order: i32,
    /// Set when the entry was created from the activity catalog.
    /// `None` for custom (name + kcal) entries.
    pub activity_catalog_id: Option<i64>,
    /// Minutes the user spent on the activity. Only set when
    /// [`activity_catalog_id`] is set; the [`kcal`] value was
    /// computed from it.
    pub duration_minutes: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct UserProfile {
    pub age: Option<u32>,
    pub sex: Option<String>,
    pub height_cm: Option<f64>,
    pub weight_kg: Option<f64>,
    pub activity_level: Option<String>,
    pub calorie_target: Option<i32>,
    pub protein_pct: i32,
    pub carbs_pct: i32,
    pub fat_pct: i32,
    pub nutrition_mode: String, // "recommended", "targets", "macros"
    /// Extra calories burned per day on top of base TDEE. Always applied;
    /// can be negative for less-active-than-usual days.
    pub additional_activity_kcal: Option<f64>,
    /// Signed weight-change goal in kg/week.
    /// Negative = weight loss (deficit), positive = gain (surplus).
    pub weight_goal_kg_per_week: Option<f64>,
    /// Whether the Thermic Effect of Food contributes to the day's
    /// effective calorie budget. Defaults to true.
    pub tef_enabled: bool,
}

impl Default for UserProfile {
    fn default() -> Self {
        Self {
            age: None,
            sex: None,
            height_cm: None,
            weight_kg: None,
            activity_level: None,
            calorie_target: None,
            protein_pct: 30,
            carbs_pct: 40,
            fat_pct: 30,
            nutrition_mode: "macros".to_string(),
            additional_activity_kcal: None,
            weight_goal_kg_per_week: None,
            tef_enabled: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db() -> Database {
        Database::open_in_memory().unwrap()
    }

    /// Create a fresh empty temp dir under /tmp. The path is a
    /// counter-based unique name so concurrent tests don't collide;
    /// the dir + everything in it is removed when the returned
    /// guard drops. A purpose-built shim instead of a tempfile dep —
    /// nothing here justifies a new third-party crate.
    struct TempDataDir(std::path::PathBuf);
    impl TempDataDir {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            // Test-only ephemeral db dir; no secrets land here.
            // nosemgrep: rust.lang.security.temp-dir.temp-dir
            let tmp = std::env::temp_dir();
            let path = tmp.join(format!("nutriterm-test-{}-{}", std::process::id(), n,));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    impl Drop for TempDataDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn unknown_diary_version_is_left_intact() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_version(version INTEGER);
                            INSERT INTO schema_version VALUES (999);",
        )
        .unwrap();
        assert!(Database::initialize(&conn).is_err());
        let version: i32 = conn
            .query_row("SELECT version FROM schema_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, 999);
    }

    #[cfg(unix)]
    #[test]
    fn opening_an_existing_directory_preserves_its_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDataDir::new();
        let dir = tmp.path().to_path_buf();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o750)).unwrap();
        let _db = Database::open(Some(&dir)).unwrap();
        let mode = std::fs::metadata(dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o750);
    }

    #[cfg(unix)]
    #[test]
    fn open_locks_down_dir_and_file_permissions_on_unix() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDataDir::new();
        let dir = tmp.path().join("diary");
        let _db = Database::open(Some(&dir)).unwrap();

        let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700, "data dir must be 0700, got {:o}", dir_mode);

        for name in ["diary.sqlite3", "diary.sqlite3-wal", "diary.sqlite3-shm"] {
            let path = dir.join(name);
            if !path.exists() {
                continue; // -shm only exists once SQLite opens with WAL
            }
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{} must be 0600, got {:o}", name, mode);
        }
    }

    fn fetch_updated_at(db: &Database, table: &str, where_clause: &str) -> String {
        let sql = format!("SELECT updated_at FROM {} WHERE {}", table, where_clause);
        db.conn
            .query_row(&sql, [], |r| r.get::<_, String>(0))
            .unwrap()
    }

    #[test]
    fn touch_trigger_bumps_updated_at_on_real_edit() {
        let db = test_db();
        // Seed a diary row with an old updated_at; the INSERT trigger
        // bumps to "now" since we passed the 1970 sentinel.
        db.conn
            .execute(
                "INSERT INTO diary_entries
                 (date, meal, food_id, gram_weight, created_at, updated_at)
                 VALUES ('2026-05-01', 'Breakfast', 9, 100, '2026-05-01T00:00:00Z',
                         '1970-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
        let after_insert = fetch_updated_at(&db, "diary_entries", "id = 1");
        // INSERT trigger bumped from sentinel — should be current
        // century, not 1970.
        assert!(after_insert.starts_with("20"), "got {}", after_insert);
        // Real edit (changing gram_weight without touching
        // updated_at) — trigger MUST fire.
        std::thread::sleep(std::time::Duration::from_millis(2));
        db.conn
            .execute(
                "UPDATE diary_entries SET gram_weight = 200 WHERE id = 1",
                [],
            )
            .unwrap();
        let after_edit = fetch_updated_at(&db, "diary_entries", "id = 1");
        assert!(
            after_edit > after_insert,
            "trigger must bump on real edit; got {} -> {}",
            after_insert,
            after_edit,
        );
    }

    #[test]
    fn touch_trigger_does_not_fire_when_caller_already_set_updated_at() {
        let db = test_db();
        db.conn
            .execute(
                "INSERT INTO diary_entries
                 (date, meal, food_id, gram_weight, created_at, updated_at)
                 VALUES ('2026-05-01', 'Breakfast', 9, 100, '2026-05-01T00:00:00Z',
                         '2026-04-01T00:00:00Z')",
                [],
            )
            .unwrap();
        let explicit_stamp = "2026-04-15T12:34:56.789Z";
        db.conn
            .execute(
                "UPDATE diary_entries SET gram_weight = 250, updated_at = ?1 WHERE id = 1",
                params![explicit_stamp],
            )
            .unwrap();
        let after = fetch_updated_at(&db, "diary_entries", "id = 1");
        assert_eq!(
            after, explicit_stamp,
            "explicit updated_at write must be preserved; got {}",
            after,
        );
    }

    #[test]
    fn touch_trigger_updates_weights() {
        let db = test_db();
        db.conn
            .execute(
                "INSERT INTO weight_log (date, weight, updated_at)
                 VALUES ('2026-05-01', 75.0, '1970-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
        let before = fetch_updated_at(&db, "weight_log", "id = 1");
        std::thread::sleep(std::time::Duration::from_millis(5));
        db.conn
            .execute("UPDATE weight_log SET weight = 76.0 WHERE id = 1", [])
            .unwrap();
        let after = fetch_updated_at(&db, "weight_log", "id = 1");
        assert!(after > before, "trigger must record weight edits");
    }

    /// Seed the nutrient IDs that `create_custom_food` needs in order
    /// to satisfy the food_nutrients FK constraint.
    fn seed_core_nutrients(db: &Database) {
        db.conn
            .execute(
                "INSERT INTO nutrients (id, name, unit) VALUES (1008, 'Energy', 'KCAL')",
                [],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO nutrients (id, name, unit) VALUES (1003, 'Protein', 'G')",
                [],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO nutrients (id, name, unit) VALUES (1004, 'Fat', 'G')",
                [],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO nutrients (id, name, unit) VALUES (1005, 'Carbs', 'G')",
                [],
            )
            .unwrap();
    }

    fn seed_test_food(db: &Database) -> i64 {
        // Insert a test nutrient
        db.conn.execute(
            "INSERT INTO nutrients (id, name, unit, display_order) VALUES (1008, 'Energy', 'KCAL', 1)",
            [],
        ).unwrap();
        db.conn.execute(
            "INSERT INTO nutrients (id, name, unit, display_order) VALUES (1003, 'Protein', 'G', 2)",
            [],
        ).unwrap();
        db.conn.execute(
            "INSERT INTO nutrients (id, name, unit, display_order) VALUES (1004, 'Total lipid (fat)', 'G', 3)",
            [],
        ).unwrap();
        db.conn.execute(
            "INSERT INTO nutrients (id, name, unit, display_order) VALUES (1005, 'Carbohydrate, by difference', 'G', 4)",
            [],
        ).unwrap();

        // Insert a test food
        db.conn.execute(
            "INSERT INTO foods (id, description, is_custom, is_recipe) VALUES (1, 'Test Chicken Breast', 0, 0)",
            [],
        ).unwrap();

        // 165 kcal, 31g protein, 0g carbs, 3.6g fat per 100g
        db.conn
            .execute("INSERT INTO food_nutrients VALUES (1, 1008, 165.0)", [])
            .unwrap();
        db.conn
            .execute("INSERT INTO food_nutrients VALUES (1, 1003, 31.0)", [])
            .unwrap();
        db.conn
            .execute("INSERT INTO food_nutrients VALUES (1, 1004, 3.6)", [])
            .unwrap();
        db.conn
            .execute("INSERT INTO food_nutrients VALUES (1, 1005, 0.0)", [])
            .unwrap();

        // Add a portion
        db.conn.execute(
            "INSERT INTO food_portions (food_id, amount, unit, gram_weight, description) VALUES (1, 1, 'breast', 172, '1 breast half')",
            [],
        ).unwrap();

        1
    }

    #[test]
    fn test_schema_creation() {
        let db = test_db();
        assert_eq!(db.food_count(), 0);
        assert!(!db.has_food_data());
    }

    #[test]
    fn test_food_lookup() {
        let db = test_db();
        let food_id = seed_test_food(&db);

        let food = db.get_food(food_id).unwrap().unwrap();
        assert_eq!(food.description, "Test Chicken Breast");
        assert!(!food.is_custom);

        let macros = db.get_food_macros(food_id).unwrap();
        assert!((macros.calories - 165.0).abs() < 0.01);
        assert!((macros.protein - 31.0).abs() < 0.01);

        let portions = db.get_food_portions(food_id).unwrap();
        assert_eq!(portions.len(), 1);
        assert!((portions[0].gram_weight - 172.0).abs() < 0.01);
    }

    // ── Day templates ────────────────────────────────

    /// Build a two-meal day so template tests have something with
    /// shape: order, units and meal slots all have to survive the round
    /// trip, not just the row count.
    fn seed_template_day(db: &Database, date: NaiveDate) -> i64 {
        let food_id = seed_test_food(db);
        db.add_diary_entry(date, "Breakfast", food_id, 1.0, Some("100g"), 100.0)
            .unwrap();
        db.add_diary_entry(date, "Breakfast", food_id, 2.0, Some("200g"), 200.0)
            .unwrap();
        db.add_diary_entry(date, "Dinner", food_id, 1.5, None, 150.0)
            .unwrap();
        food_id
    }

    #[test]
    fn save_day_as_template_freezes_entries_and_survives_source_deletion() {
        let db = test_db();
        let source = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
        seed_template_day(&db, source);

        let tid = db.save_day_as_template(source, "Usual").unwrap();

        // The whole point of a template over copy_day: deleting the day
        // it came from must not empty it.
        for e in db.get_diary_entries(source).unwrap() {
            db.delete_diary_entry(e.id).unwrap();
        }
        assert!(db.get_diary_entries(source).unwrap().is_empty());

        let templates = db.list_day_templates().unwrap();
        assert_eq!(templates.len(), 1);
        assert_eq!(templates[0].name, "Usual");
        assert_eq!(templates[0].entry_count, 3, "template kept its own copy");
        assert!(!templates[0].is_default);
        assert_eq!(templates[0].id, tid);
    }

    #[test]
    fn apply_day_template_reproduces_meals_units_and_order() {
        let db = test_db();
        let source = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
        let target = NaiveDate::from_ymd_opt(2026, 9, 2).unwrap();
        seed_template_day(&db, source);
        let tid = db.save_day_as_template(source, "Usual").unwrap();

        let written = db.apply_day_template(tid, target, false).unwrap();
        assert_eq!(written, 3);

        let got = db.get_diary_entries(target).unwrap();
        assert_eq!(got.len(), 3);

        let breakfast: Vec<_> = got.iter().filter(|e| e.meal == "Breakfast").collect();
        assert_eq!(breakfast.len(), 2);
        // Order within the meal is preserved, so "100g then 200g" does
        // not silently become "200g then 100g".
        assert!((breakfast[0].gram_weight - 100.0).abs() < 0.01);
        assert!((breakfast[1].gram_weight - 200.0).abs() < 0.01);
        assert_eq!(breakfast[0].serving_unit.as_deref(), Some("100g"));

        // A meal with no serving unit round-trips as NULL, not "".
        let dinner: Vec<_> = got.iter().filter(|e| e.meal == "Dinner").collect();
        assert_eq!(dinner.len(), 1);
        assert_eq!(dinner[0].serving_unit, None);

        // The target day gained the meal slots the entries need.
        let slots = db.get_daily_meals(target).unwrap();
        assert!(slots.contains(&"Breakfast".to_string()));
        assert!(slots.contains(&"Dinner".to_string()));
    }

    #[test]
    fn apply_day_template_appends_or_replaces() {
        let db = test_db();
        let source = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
        let target = NaiveDate::from_ymd_opt(2026, 9, 2).unwrap();
        let food_id = seed_template_day(&db, source);
        let tid = db.save_day_as_template(source, "Usual").unwrap();

        db.add_diary_entry(target, "Lunch", food_id, 1.0, Some("50g"), 50.0)
            .unwrap();

        // Append leaves what was already logged alone.
        db.apply_day_template(tid, target, false).unwrap();
        let after_append = db.get_diary_entries(target).unwrap();
        assert_eq!(after_append.len(), 4);
        assert_eq!(after_append.iter().filter(|e| e.meal == "Lunch").count(), 1);

        // Replace clears the day first — the pre-existing Lunch row goes.
        db.apply_day_template(tid, target, true).unwrap();
        let after_replace = db.get_diary_entries(target).unwrap();
        assert_eq!(after_replace.len(), 3);
        assert_eq!(
            after_replace.iter().filter(|e| e.meal == "Lunch").count(),
            0
        );
    }

    #[test]
    fn default_template_applies_once_and_respects_a_deliberately_emptied_day() {
        let db = test_db();
        let day = Local::now().date_naive();
        let source = day.pred_opt().unwrap();
        seed_template_day(&db, source);
        let tid = db.save_day_as_template(source, "Usual").unwrap();

        // No default set yet.
        assert_eq!(db.maybe_apply_default_template(day).unwrap(), None);

        db.set_default_day_template(Some(tid)).unwrap();
        assert_eq!(db.default_day_template().unwrap(), Some(tid));

        assert_eq!(db.maybe_apply_default_template(day).unwrap(), Some(3));
        assert_eq!(db.get_diary_entries(day).unwrap().len(), 3);

        // Second visit to the same day is a no-op, not a double-stamp.
        assert_eq!(db.maybe_apply_default_template(day).unwrap(), None);
        assert_eq!(db.get_diary_entries(day).unwrap().len(), 3);

        // The user clears the day on purpose; it must stay cleared.
        for e in db.get_diary_entries(day).unwrap() {
            db.delete_diary_entry(e.id).unwrap();
        }
        assert_eq!(db.maybe_apply_default_template(day).unwrap(), None);
        assert!(db.get_diary_entries(day).unwrap().is_empty());
    }

    #[test]
    fn default_template_skips_used_days_including_ones_cleared_elsewhere() {
        let db = test_db();
        let day = Local::now().date_naive();
        let source = day.pred_opt().unwrap();
        let food_id = seed_template_day(&db, source);
        let tid = db.save_day_as_template(source, "Usual").unwrap();
        db.set_default_day_template(Some(tid)).unwrap();

        let id = db
            .add_diary_entry(day, "Lunch", food_id, 1.0, Some("50g"), 50.0)
            .unwrap();
        assert_eq!(db.maybe_apply_default_template(day).unwrap(), None);
        db.delete_diary_entry(id).unwrap();
        assert_eq!(db.maybe_apply_default_template(day).unwrap(), None);
        assert!(db.get_diary_entries(day).unwrap().is_empty());
    }

    #[test]
    fn default_template_never_fills_a_past_or_future_day() {
        let db = test_db();
        let today = Local::now().date_naive();
        let past = today.pred_opt().unwrap();
        let source = past.pred_opt().unwrap();
        seed_template_day(&db, source);
        let tid = db.save_day_as_template(source, "Usual").unwrap();
        db.set_default_day_template(Some(tid)).unwrap();

        let writes = db.total_changes();
        let future = today.succ_opt().unwrap();
        for date in [past, future] {
            assert_eq!(db.maybe_apply_default_template(date).unwrap(), None);
            assert!(db.get_diary_entries(date).unwrap().is_empty());
        }
        assert_eq!(db.total_changes(), writes);
        assert_eq!(db.maybe_apply_default_template(today).unwrap(), Some(3));
        assert_eq!(db.apply_day_template(tid, future, false).unwrap(), 3);
    }

    #[test]
    fn only_one_template_can_be_default() {
        let db = test_db();
        let source = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
        seed_template_day(&db, source);
        let a = db.save_day_as_template(source, "A").unwrap();
        let b = db.save_day_as_template(source, "B").unwrap();

        db.set_default_day_template(Some(a)).unwrap();
        db.set_default_day_template(Some(b)).unwrap();

        assert_eq!(db.default_day_template().unwrap(), Some(b));
        let defaults = db
            .list_day_templates()
            .unwrap()
            .into_iter()
            .filter(|t| t.is_default)
            .count();
        assert_eq!(defaults, 1, "partial unique index must hold");

        // Clearing leaves none.
        db.set_default_day_template(None).unwrap();
        assert_eq!(db.default_day_template().unwrap(), None);
    }

    #[test]
    fn deleting_a_template_removes_it_from_the_list_and_clears_default() {
        let db = test_db();
        let day = Local::now().date_naive();
        let source = day.pred_opt().unwrap();
        seed_template_day(&db, source);
        let tid = db.save_day_as_template(source, "Usual").unwrap();
        db.set_default_day_template(Some(tid)).unwrap();

        db.delete_day_template(tid).unwrap();

        assert!(db.list_day_templates().unwrap().is_empty());
        // A deleted template must not keep auto-stamping new days.
        assert_eq!(db.default_day_template().unwrap(), None);
        assert_eq!(db.maybe_apply_default_template(day).unwrap(), None);
    }

    #[test]
    fn applying_a_template_revives_a_removed_meal_slot() {
        let db = test_db();
        let source = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
        let target = NaiveDate::from_ymd_opt(2026, 9, 8).unwrap();
        seed_template_day(&db, source);
        let tid = db.save_day_as_template(source, "Usual").unwrap();

        // Materialize the day's slots from the global template, then
        // drop just Breakfast. The other slots have to stay live: a day
        // with zero live rows falls back to the global template on the
        // next read (see daily_meal_layout), which would resurrect
        // Breakfast on its own and make this test prove nothing.
        let initial = db.get_daily_meals(target).unwrap();
        assert!(initial.len() > 1, "fallback should seed several slots");
        db.remove_daily_meal(target, "Breakfast").unwrap();
        assert!(!db
            .get_daily_meals(target)
            .unwrap()
            .contains(&"Breakfast".to_string()));

        db.apply_day_template(tid, target, false).unwrap();

        // Otherwise the entries would render under a heading that the
        // day doesn't have.
        assert!(db
            .get_daily_meals(target)
            .unwrap()
            .contains(&"Breakfast".to_string()));
    }

    #[test]
    fn test_diary_crud() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();

        // Add entry
        let entry_id = db
            .add_diary_entry(today, "Lunch", food_id, 1.0, Some("100g"), 100.0)
            .unwrap();
        assert!(entry_id > 0);

        // Read entries
        let entries = db.get_diary_entries(today).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].food_name, "Test Chicken Breast");
        assert!((entries[0].calories.unwrap() - 165.0).abs() < 0.01);
        assert_eq!(entries[0].meal, "Lunch");

        // Add second entry (200g)
        db.add_diary_entry(today, "Dinner", food_id, 2.0, Some("200g"), 200.0)
            .unwrap();

        // Daily totals
        let totals = db.daily_macro_totals(today).unwrap();
        assert!((totals.calories - 495.0).abs() < 0.1); // 165 + 330
        assert!((totals.protein - 93.0).abs() < 0.1); // 31 + 62

        // Delete first entry
        db.delete_diary_entry(entry_id).unwrap();
        let entries = db.get_diary_entries(today).unwrap();
        assert_eq!(entries.len(), 1);

        // Move entry
        db.move_diary_entry(entries[0].id, "Snacks").unwrap();
        let entries = db.get_diary_entries(today).unwrap();
        assert_eq!(entries[0].meal, "Snacks");

        // Test meal management
        let meals = db.get_meals().unwrap();
        assert_eq!(meals.len(), 4);
        assert_eq!(meals[0], "Breakfast");

        // Add custom meal
        assert!(db.add_meal("Pre-workout").unwrap());
        assert_eq!(db.get_meals().unwrap().len(), 5);

        // Rename meal
        assert!(db.rename_meal("Snacks", "Evening Snacks").unwrap());
        let entries = db.get_diary_entries(today).unwrap();
        assert_eq!(entries[0].meal, "Evening Snacks");

        // Can't remove meal with entries
        assert!(!db.remove_meal("Evening Snacks").unwrap());
        // Can remove empty meal
        assert!(db.remove_meal("Pre-workout").unwrap());
    }

    #[test]
    fn test_custom_food() {
        let db = test_db();
        // Need nutrient definitions for custom food macros
        db.conn
            .execute(
                "INSERT INTO nutrients (id, name, unit) VALUES (1008, 'Energy', 'KCAL')",
                [],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO nutrients (id, name, unit) VALUES (1003, 'Protein', 'G')",
                [],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO nutrients (id, name, unit) VALUES (1004, 'Fat', 'G')",
                [],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO nutrients (id, name, unit) VALUES (1005, 'Carbs', 'G')",
                [],
            )
            .unwrap();

        let id = db
            .create_custom_food("My Protein Bar", 200.0, 20.0, 25.0, 8.0)
            .unwrap();
        assert!(id < 0); // Custom foods use negative IDs

        let food = db.get_food(id).unwrap().unwrap();
        assert_eq!(food.description, "My Protein Bar");
        assert!(food.is_custom);

        let macros = db.get_food_macros(id).unwrap();
        assert!((macros.calories - 200.0).abs() < 0.01);
        assert!((macros.protein - 20.0).abs() < 0.01);

        // Delete custom food
        assert!(db.delete_custom_food(id).unwrap());
        assert!(db.get_food(id).unwrap().is_none());
    }

    #[test]
    fn test_weight_tracking() {
        let db = test_db();
        let today = Local::now().date_naive();

        db.log_weight(today, 80.5, Some("morning")).unwrap();
        let entries = db.weight_entries(7).unwrap();
        assert_eq!(entries.len(), 1);
        assert!((entries[0].1 - 80.5).abs() < 0.01);

        // Update same day
        db.log_weight(today, 80.3, None).unwrap();
        let entries = db.weight_entries(7).unwrap();
        assert_eq!(entries.len(), 1);
        assert!((entries[0].1 - 80.3).abs() < 0.01);
    }

    #[test]
    fn test_user_profile() {
        let db = test_db();

        // Default profile
        let profile = db.get_profile().unwrap();
        assert!(profile.age.is_none());
        assert_eq!(profile.protein_pct, 30);

        // Save profile
        let mut profile = profile;
        profile.age = Some(30);
        profile.sex = Some("male".to_string());
        profile.weight_kg = Some(80.0);
        profile.height_cm = Some(180.0);
        profile.activity_level = Some("moderate".to_string());
        db.save_profile(&profile).unwrap();

        let loaded = db.get_profile().unwrap();
        assert_eq!(loaded.age, Some(30));
        assert_eq!(loaded.sex.as_deref(), Some("male"));
    }

    #[test]
    fn existing_catalog_corrects_only_unchanged_dfe_rows_on_reopen() {
        let db = test_db();
        db.conn
            .execute_batch(
                "INSERT OR IGNORE INTO nutrients (id, name, unit)
                    VALUES (1177, 'Total folate', 'mcg'), (1190, 'Folate DFE', 'mcg');
                 INSERT INTO food_sources (id, code, name) VALUES (55, 'supplements', 'Supplements');
                 INSERT INTO foods (id, source_id, source_food_id, description) VALUES
                    (2163170, 55, 'supp_12', 'Folate (Folic Acid) 400 mcg DFE'),
                    (2163171, 55, 'supp_13', 'Folate (Folic Acid) 800 mcg DFE'),
                    (2163172, 55, 'supp_14', 'Methylfolate 1000 mcg DFE');
                 INSERT INTO food_nutrients (food_id, nutrient_id, amount) VALUES
                    (2163170, 1177, 80000), (2163171, 1177, 123),
                    (2163172, 1177, 200000), (2163172, 1190, 777);",
            )
            .unwrap();
        for _ in 0..2 {
            Database::initialize(&db.conn).unwrap();
            let values = |id| {
                db.get_food_nutrients(id)
                    .unwrap()
                    .into_iter()
                    .map(|n| (n.nutrient_id, n.amount))
                    .collect::<std::collections::HashMap<_, _>>()
            };
            assert_eq!(values(2163170), [(1190, 80000.0)].into());
            assert_eq!(values(2163171), [(1177, 123.0)].into());
            assert_eq!(values(2163172), [(1177, 200000.0), (1190, 777.0)].into());
        }
    }

    #[test]
    fn coverage_counts_zeros_and_excludes_deleted_entries() {
        let db = test_db();
        let date = Local::now().date_naive();
        let id = seed_test_food(&db);
        db.conn
            .execute_batch(
                "UPDATE food_nutrients SET amount = 0 WHERE food_id = 1 AND nutrient_id = 1003;
             INSERT INTO foods (id, description, is_custom) VALUES (-9, 'No data', 1);",
            )
            .unwrap();
        let a = db
            .add_diary_entry(date, "Lunch", id, 1.0, None, 100.0)
            .unwrap();
        db.add_diary_entry(date, "Lunch", -9, 1.0, None, 100.0)
            .unwrap();
        let mixed = db.nutrient_report(date).unwrap();
        assert_eq!((mixed.entries, mixed.reported(PROTEIN)), (2, 1));
        assert_eq!(mixed.amount(PROTEIN), Some(0.0));
        db.delete_diary_entry(a).unwrap();
        let missing = db.nutrient_report(date).unwrap();
        assert_eq!((missing.entries, missing.reported(PROTEIN)), (1, 0));
        assert_eq!(missing.amount(PROTEIN), None);
        assert!(db.diary_entry(a).is_err());
    }

    #[test]
    fn test_daily_nutrient_totals() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();

        // No entries — totals should be empty
        let totals = db.daily_nutrient_totals(today).unwrap();
        assert!(totals.is_empty());

        // Add 200g of test food (165 kcal/100g → 330 kcal)
        db.add_diary_entry(today, "Lunch", food_id, 1.0, Some("200g"), 200.0)
            .unwrap();

        let totals = db.daily_nutrient_totals(today).unwrap();
        assert!(!totals.is_empty());

        // Find energy in totals
        let energy = totals.iter().find(|nv| nv.nutrient_id == 1008).unwrap();
        assert!((energy.amount - 330.0).abs() < 0.1);

        // Protein: 31g/100g × 2 = 62g
        let protein = totals.iter().find(|nv| nv.nutrient_id == 1003).unwrap();
        assert!((protein.amount - 62.0).abs() < 0.1);
    }

    #[test]
    fn trend_window_counts_today_and_keeps_unknowns_distinct_from_zero() {
        let db = test_db();
        let today = Local::now().date_naive();
        let zero = db.create_custom_food("Water", 0.0, 0.0, 0.0, 0.0).unwrap();
        let unknown = db.insert_custom_food("Mystery", [None; 7], None).unwrap();
        for offset in [-7, -6, 0, 1] {
            let date = today + chrono::Duration::days(offset);
            db.add_diary_entry(date, "Lunch", zero, 1.0, None, 100.0)
                .unwrap();
        }
        db.add_diary_entry(today, "Lunch", unknown, 1.0, None, 100.0)
            .unwrap();
        let first = today - chrono::Duration::days(6);
        assert_eq!(
            db.nutrient_days(ENERGY_KCAL, 7).unwrap(),
            vec![(first, Some(0.0)), (today, None)]
        );
        assert_eq!(db.daily_calories(7).unwrap(), vec![(first, 0.0)]);
        assert!(db.daily_calories(0).unwrap().is_empty());
    }

    #[test]
    fn test_daily_calories_trend() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();

        // Log food on today
        db.add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();

        let trend = db.daily_calories(7).unwrap();
        assert_eq!(trend.len(), 1);
        assert_eq!(trend[0].0, today);
        assert!((trend[0].1 - 165.0).abs() < 0.1);
    }

    #[test]
    fn test_daily_nutrient_trend() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();

        db.add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();

        // Protein trend (nutrient_id 1003)
        let trend = db.daily_nutrient_trend(1003, 7).unwrap();
        assert_eq!(trend.len(), 1);
        assert!((trend[0].1 - 31.0).abs() < 0.1);
    }

    #[test]
    fn test_swap_diary_sort_order() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();

        let id1 = db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        let id2 = db
            .add_diary_entry(today, "Lunch", food_id, 2.0, None, 200.0)
            .unwrap();

        let entries = db.get_diary_entries(today).unwrap();
        assert_eq!(entries[0].id, id1);
        assert_eq!(entries[1].id, id2);

        // Swap order
        db.swap_diary_sort_order(id1, id2).unwrap();

        let entries = db.get_diary_entries(today).unwrap();
        assert_eq!(entries[0].id, id2);
        assert_eq!(entries[1].id, id1);
    }

    #[test]
    fn test_update_diary_serving() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();

        let id = db
            .add_diary_entry(today, "Lunch", food_id, 1.0, Some("100g"), 100.0)
            .unwrap();

        // Update serving
        db.update_diary_entry_serving(id, 2.0, 200.0).unwrap();

        let entries = db.get_diary_entries(today).unwrap();
        assert!((entries[0].gram_weight - 200.0).abs() < 0.01);
        assert!((entries[0].calories.unwrap() - 330.0).abs() < 0.1); // 165 * 2
    }

    #[test]
    fn test_move_diary_entry() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();

        let id = db
            .add_diary_entry(today, "Breakfast", food_id, 1.0, None, 100.0)
            .unwrap();

        let entries = db.get_diary_entries(today).unwrap();
        assert_eq!(entries[0].meal, "Breakfast");

        db.move_diary_entry(id, "Dinner").unwrap();

        let entries = db.get_diary_entries(today).unwrap();
        assert_eq!(entries[0].meal, "Dinner");
    }

    #[test]
    fn test_meal_reorder() {
        let db = test_db();

        let meals = db.get_meals().unwrap();
        assert_eq!(meals, vec!["Breakfast", "Lunch", "Dinner", "Snacks"]);

        // Move Dinner before Breakfast
        db.reorder_meal_before("Dinner", "Breakfast").unwrap();

        let meals = db.get_meals().unwrap();
        assert_eq!(meals[0], "Dinner");
        assert_eq!(meals[1], "Breakfast");
    }

    #[test]
    fn test_meal_add_duplicate() {
        let db = test_db();

        // Adding a duplicate should return false
        assert!(!db.add_meal("Breakfast").unwrap());
        assert_eq!(db.get_meals().unwrap().len(), 4);
    }

    #[test]
    fn test_meal_rename_updates_entries() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();

        db.add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();

        db.rename_meal("Lunch", "Midday Meal").unwrap();

        let entries = db.get_diary_entries(today).unwrap();
        assert_eq!(entries[0].meal, "Midday Meal");

        let meals = db.get_meals().unwrap();
        assert!(meals.contains(&"Midday Meal".to_string()));
        assert!(!meals.contains(&"Lunch".to_string()));
    }

    #[test]
    fn test_rename_daily_meal_tombstones_old_and_creates_new() {
        let db = test_db();
        let today = Local::now().date_naive();
        let date_str = today.format("%Y-%m-%d").to_string();
        db.add_daily_meal(today, "breakfast").unwrap();

        let renamed = db
            .rename_daily_meal(today, "breakfast", "breakfast (11:30am)")
            .unwrap();
        assert!(renamed);

        let old_deleted_at: Option<String> = db
            .conn
            .query_row(
                "SELECT deleted_at FROM daily_meals WHERE date = ?1 AND meal_name = ?2",
                params![date_str, "breakfast"],
                |row| row.get(0),
            )
            .unwrap();
        assert!(old_deleted_at.is_some(), "old row should be tombstoned");

        let new_deleted_at: Option<String> = db
            .conn
            .query_row(
                "SELECT deleted_at FROM daily_meals WHERE date = ?1 AND meal_name = ?2",
                params![date_str, "breakfast (11:30am)"],
                |row| row.get(0),
            )
            .unwrap();
        assert!(new_deleted_at.is_none(), "new row should be live");
    }

    #[test]
    fn test_daily_meal_sort_ties_use_the_name() {
        let db = test_db();
        let today = Local::now().date_naive();
        db.add_daily_meal(today, "Late").unwrap();
        db.add_daily_meal(today, "Early").unwrap();
        db.conn
            .execute(
                "UPDATE daily_meals SET sort_order = 1 WHERE date = ?1",
                params![today.to_string()],
            )
            .unwrap();
        let mut expected = db.get_meals().unwrap();
        expected.extend(["Late".into(), "Early".into()]);
        expected.sort();
        assert_eq!(db.get_daily_meals(today).unwrap(), expected);
    }

    #[test]
    fn test_rename_daily_meal_preserves_sort_order() {
        let db = test_db();
        let today = Local::now().date_naive();
        let date_str = today.format("%Y-%m-%d").to_string();
        db.add_daily_meal(today, "breakfast").unwrap();
        db.add_daily_meal(today, "lunch").unwrap();
        db.add_daily_meal(today, "dinner").unwrap();
        let pre: i32 = db
            .conn
            .query_row(
                "SELECT sort_order FROM daily_meals WHERE date = ?1 AND meal_name = ?2",
                params![date_str, "lunch"],
                |row| row.get(0),
            )
            .unwrap();

        db.rename_daily_meal(today, "lunch", "midday").unwrap();
        let post: i32 = db
            .conn
            .query_row(
                "SELECT sort_order FROM daily_meals
                 WHERE date = ?1 AND meal_name = ?2 AND deleted_at IS NULL",
                params![date_str, "midday"],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(pre, post);
    }

    #[test]
    fn test_rename_daily_meal_repoints_diary_entries() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();
        db.add_daily_meal(today, "breakfast").unwrap();
        db.add_diary_entry(today, "breakfast", food_id, 1.0, None, 100.0)
            .unwrap();

        db.rename_daily_meal(today, "breakfast", "breakfast (11:30am)")
            .unwrap();
        let entries = db.get_diary_entries(today).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].meal, "breakfast (11:30am)");
    }

    #[test]
    fn test_rename_daily_meal_refuses_live_collision() {
        let db = test_db();
        let today = Local::now().date_naive();
        db.add_daily_meal(today, "breakfast").unwrap();
        db.add_daily_meal(today, "lunch").unwrap();

        let err = db
            .rename_daily_meal(today, "breakfast", "lunch")
            .unwrap_err();
        assert!(
            err.to_string().contains("already exists"),
            "expected a 'already exists' error, got: {}",
            err
        );
    }

    #[test]
    fn test_rename_daily_meal_revives_tombstoned_target() {
        // If the target name was previously soft-deleted on this date,
        // the rename should revive that row in place rather than fail.
        let db = test_db();
        let today = Local::now().date_naive();
        let date_str = today.format("%Y-%m-%d").to_string();
        db.add_daily_meal(today, "breakfast").unwrap();
        db.add_daily_meal(today, "brunch").unwrap();
        db.remove_daily_meal(today, "brunch").unwrap();

        // Now rename breakfast → brunch. The previously-tombstoned
        // brunch row gets revived with breakfast's sort_order.
        let renamed = db.rename_daily_meal(today, "breakfast", "brunch").unwrap();
        assert!(renamed);
        let brunch_deleted_at: Option<String> = db
            .conn
            .query_row(
                "SELECT deleted_at FROM daily_meals WHERE date = ?1 AND meal_name = ?2",
                params![date_str, "brunch"],
                |row| row.get(0),
            )
            .unwrap();
        assert!(brunch_deleted_at.is_none(), "brunch should be revived");
    }

    #[test]
    fn test_rename_daily_meal_noop_on_same_name() {
        let db = test_db();
        let today = Local::now().date_naive();
        db.add_daily_meal(today, "breakfast").unwrap();
        let r = db
            .rename_daily_meal(today, "breakfast", "breakfast")
            .unwrap();
        assert!(!r);
    }

    #[test]
    fn test_rename_daily_meal_missing_old_returns_false() {
        let db = test_db();
        let today = Local::now().date_naive();
        let r = db
            .rename_daily_meal(today, "doesnotexist", "newname")
            .unwrap();
        assert!(!r);
    }

    #[test]
    fn test_food_log_counts() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();

        // No entries — empty counts
        let counts = db.food_history();
        assert!(counts.is_empty());

        // Add 3 entries for same food
        db.add_diary_entry(today, "Breakfast", food_id, 1.0, None, 100.0)
            .unwrap();
        db.add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        db.add_diary_entry(today, "Dinner", food_id, 1.0, None, 100.0)
            .unwrap();

        let counts = db.food_history();
        assert_eq!(counts[&food_id].0, 3);
    }

    #[test]
    fn local_foods_and_recipes_are_indexed_and_recipe_errors_roll_back() {
        let db = test_db();
        let first = db
            .create_custom_food("Banana", 90.0, 1.0, 20.0, 0.0)
            .unwrap();
        db.rebuild_fts_index().unwrap();
        let mut nutrients = [None; 7];
        nutrients[0] = Some(0.0);
        let second = db
            .insert_custom_food("Frozen banana", nutrients, None)
            .unwrap();
        let bad = db.create_recipe("Bad banana", &[(first, 50.0), (first, 70.0)], 2.0);
        assert!(bad.is_err());
        assert_eq!(db.food_count(), 2);
        let recipe = db
            .create_recipe("Iced banana", &[(first, 50.0), (second, 50.0)], 1.0)
            .unwrap();
        let hits = db.search_foods("banana", 20);
        for id in [first, second, recipe] {
            assert!(hits.iter().any(|row| row.0 == id));
        }
        let values = db.get_food_nutrients(recipe).unwrap();
        assert_eq!(values.len(), 1);
        assert_eq!(values[0].nutrient_id, ENERGY_KCAL);
        assert_eq!(values[0].amount, 45.0);
        db.conn
            .execute_batch(
                "CREATE TEMP TRIGGER fail_portion BEFORE INSERT ON food_portions
             BEGIN SELECT RAISE(ABORT, 'failed serving'); END;",
            )
            .unwrap();
        assert!(db.create_recipe("Failed", &[(first, 10.0)], 1.0).is_err());
        assert_eq!(db.food_count(), 3);
        assert!(db.search_foods("failed", 5).is_empty());
    }

    #[test]
    fn reopening_repairs_missing_local_search_entries() {
        let temp = TempDataDir::new();
        let dir = temp.path().to_path_buf();
        let db = Database::open(Some(&dir)).unwrap();
        let id = db
            .create_custom_food("Green banana", 80.0, 1.0, 19.0, 0.0)
            .unwrap();
        db.conn
            .execute("DELETE FROM foods_fts WHERE rowid = ?1", [id])
            .unwrap();
        drop(db);
        let db = Database::open(Some(&dir)).unwrap();
        assert_eq!(db.search_foods("banana", 2)[0].0, id);
    }

    #[test]
    fn test_recipe_creation() {
        let db = test_db();
        let food_id = seed_test_food(&db);

        // Create a recipe with 200g of test food, 2 servings
        let recipe_id = db
            .create_recipe("Test Recipe", &[(food_id, 200.0)], 2.0)
            .unwrap();
        assert!(recipe_id < 0); // Recipes use negative IDs

        let food = db.get_food(recipe_id).unwrap().unwrap();
        assert_eq!(food.description, "Test Recipe");
        assert!(food.is_recipe);

        // Recipe macros should be per 100g of one serving
        // Total: 200g → 330 kcal, per serving (100g): 165 kcal per 100g
        let macros = db.get_food_macros(recipe_id).unwrap();
        assert!((macros.calories - 165.0).abs() < 1.0);

        // Should have a "1 serving" portion
        let portions = db.get_food_portions(recipe_id).unwrap();
        assert!(!portions.is_empty());
        assert!((portions[0].gram_weight - 100.0).abs() < 0.1);
    }

    #[test]
    fn test_schema_has_all_tables() {
        let db = test_db();
        let tables: Vec<String> = {
            let mut stmt = db
                .conn
                .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
                .unwrap();
            stmt.query_map([], |row| row.get(0))
                .unwrap()
                .filter_map(|r| r.ok())
                .collect()
        };

        assert!(tables.contains(&"foods".to_string()));
        assert!(tables.contains(&"food_nutrients".to_string()));
        assert!(tables.contains(&"food_portions".to_string()));
        assert!(tables.contains(&"food_categories".to_string()));
        assert!(tables.contains(&"food_sources".to_string()));
        assert!(tables.contains(&"nutrients".to_string()));
        assert!(tables.contains(&"diary_entries".to_string()));
        assert!(tables.contains(&"meals".to_string()));
        assert!(tables.contains(&"recipe_ingredients".to_string()));
        assert!(tables.contains(&"weight_log".to_string()));
        assert!(tables.contains(&"user_profile".to_string()));
        assert!(tables.contains(&"schema_version".to_string()));
        assert!(tables.contains(&"import_batches".to_string()));
    }

    #[test]
    fn test_provenance_columns_present() {
        let db = test_db();
        for table in [
            "diary_entries",
            "foods",
            "weight_log",
            "body_fat_log",
            "activity_entries",
            "daily_notes",
            "daily_meals",
        ] {
            for col in ["import_source", "import_batch_id", "import_external_id"] {
                let sql = format!("SELECT {col} FROM {table} LIMIT 0");
                db.conn
                    .prepare(&sql)
                    .unwrap_or_else(|e| panic!("missing {table}.{col}: {e}"));
            }
        }
    }

    #[test]
    fn test_import_batches_constraints() {
        // The CHECK constraints on source / mode / status protect
        // against typos at the call site — a malformed batch should
        // be rejected at insert time.
        let db = test_db();
        let bad_source = db.conn.execute(
            "INSERT INTO import_batches (id, source, mode, status)
             VALUES ('test-1', 'fitbit', 'skip', 'running')",
            [],
        );
        assert!(bad_source.is_err(), "source CHECK should reject 'fitbit'");

        let bad_mode = db.conn.execute(
            "INSERT INTO import_batches (id, source, mode, status)
             VALUES ('test-2', 'cronometer', 'merge', 'running')",
            [],
        );
        assert!(bad_mode.is_err(), "mode CHECK should reject 'merge'");

        let ok = db.conn.execute(
            "INSERT INTO import_batches (id, source, mode, status)
             VALUES ('test-3', 'cronometer', 'skip', 'success')",
            [],
        );
        assert!(ok.is_ok(), "valid batch should insert: {:?}", ok.err());
    }

    #[test]
    fn test_import_batches_accepts_loseit_source() {
        let db = test_db();
        for src in ["cronometer", "mfp", "loseit"] {
            let id = format!("test-{src}");
            let res = db.conn.execute(
                "INSERT INTO import_batches (id, source, mode, status)
                 VALUES (?1, ?2, 'skip', 'success')",
                rusqlite::params![id, src],
            );
            assert!(
                res.is_ok(),
                "the schema should accept {src}: {:?}",
                res.err()
            );
        }
        let bad = db.conn.execute(
            "INSERT INTO import_batches (id, source, mode, status)
             VALUES ('test-fitbit', 'fitbit', 'skip', 'success')",
            [],
        );
        assert!(bad.is_err(), "the schema should still reject 'fitbit'");
    }

    #[test]
    fn test_dedupe_index_only_for_imports() {
        // The partial unique index on (import_source, import_external_id)
        // WHERE import_source IS NOT NULL must allow many manual rows
        // (NULL source) but reject duplicate (source, external_id)
        // pairs from imports.
        let db = test_db();
        // Two manual notes on different dates (PK is date) — neither
        // sets import_source, so the partial unique index is irrelevant.
        let now = "2026-01-01T00:00:00Z";
        db.conn
            .execute(
                "INSERT INTO daily_notes (date, note, updated_at)
             VALUES ('2026-01-01', 'a', ?1)",
                [now],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO daily_notes (date, note, updated_at)
             VALUES ('2026-01-02', 'b', ?1)",
                [now],
            )
            .unwrap();

        // Two imported notes with the same source + external_id —
        // second should fail the partial unique index.
        db.conn
            .execute(
                "INSERT INTO daily_notes
                (date, note, updated_at, import_source, import_external_id)
             VALUES ('2026-02-01', 'imp', ?1, 'cronometer', 'shared-key')",
                [now],
            )
            .unwrap();
        let dup = db.conn.execute(
            "INSERT INTO daily_notes
                (date, note, updated_at, import_source, import_external_id)
             VALUES ('2026-02-02', 'imp', ?1, 'cronometer', 'shared-key')",
            [now],
        );
        assert!(
            dup.is_err(),
            "duplicate import_external_id should be rejected"
        );
    }

    #[test]
    fn test_default_meals_seeded() {
        let db = test_db();
        let meals = db.get_meals().unwrap();
        assert_eq!(meals, vec!["Breakfast", "Lunch", "Dinner", "Snacks"]);
    }

    #[test]
    fn test_get_food_nutrients() {
        let db = test_db();
        let food_id = seed_test_food(&db);

        let nutrients = db.get_food_nutrients(food_id).unwrap();
        assert_eq!(nutrients.len(), 4); // Energy, Protein, Fat, Carbs

        let energy = nutrients.iter().find(|n| n.nutrient_id == 1008).unwrap();
        assert!((energy.amount - 165.0).abs() < 0.01);
        assert_eq!(energy.nutrient_name, "Energy");
        assert_eq!(energy.unit, "KCAL");
    }

    #[test]
    fn search_details_follow_rank_and_use_the_same_first_portion_as_log() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        db.conn
            .execute_batch(
                "INSERT INTO food_portions (food_id, amount, unit, gram_weight)
               VALUES (1, 1, 'g', 1);
             INSERT INTO foods (id, description, is_custom) VALUES (-7, 'Second', 1);",
            )
            .unwrap();
        assert!(db.search_details(&[]).unwrap().is_empty());
        let mut ids = vec![-7, food_id, 999, food_id];
        ids.extend(10..1020);
        let rows = db.search_details(&ids).unwrap();
        assert_eq!(rows.len(), ids.len());
        for (i, id) in ids.iter().copied().take(4).enumerate() {
            let details = &rows[i];
            assert_eq!(
                details.calories_per_100g,
                (id == food_id).then(|| db.get_food_macros(id).unwrap().calories)
            );
            assert_eq!(
                details.calories_per_100g,
                db.search_macros(id).unwrap().kcal
            );
            assert_eq!(details.source, db.get_food_source_code(id));
            assert_eq!(
                details.default_portion_g,
                db.get_food_portions(id)
                    .unwrap()
                    .first()
                    .map(|p| p.gram_weight)
                    .or(Some(100.0))
            );
        }
        assert_eq!(rows[1].default_portion_g, Some(172.0));
    }

    #[test]
    fn test_food_portions() {
        let db = test_db();
        let food_id = seed_test_food(&db);

        let portions = db.get_food_portions(food_id).unwrap();
        assert_eq!(portions.len(), 1);
        assert_eq!(portions[0].food_id, food_id);
        assert!((portions[0].gram_weight - 172.0).abs() < 0.01);
        assert_eq!(portions[0].description.as_deref(), Some("1 breast half"));
    }

    #[test]
    fn test_all_food_ids_and_descriptions() {
        let db = test_db();
        seed_test_food(&db);

        let foods = db.all_food_ids_and_descriptions().unwrap();
        assert_eq!(foods.len(), 1);
        assert_eq!(foods[0].0, 1);
        assert_eq!(foods[0].1, "Test Chicken Breast");
    }

    #[test]
    fn test_delete_custom_food_not_custom() {
        let db = test_db();
        let food_id = seed_test_food(&db);

        // Can't delete non-custom food
        assert!(!db.delete_custom_food(food_id).unwrap());
        assert!(db.get_food(food_id).unwrap().is_some());
    }

    #[test]
    fn test_delete_custom_food_is_soft_delete() {
        let db = test_db();
        seed_core_nutrients(&db);
        let id = db
            .create_custom_food("Tombstone Bar", 100.0, 10.0, 10.0, 5.0)
            .unwrap();
        assert!(db.delete_custom_food(id).unwrap());
        // get_food filters deleted_at → looks gone from the API
        assert!(db.get_food(id).unwrap().is_none());
        // But the raw row is still there with a tombstone
        let deleted_at: Option<String> = db
            .conn
            .query_row(
                "SELECT deleted_at FROM foods WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert!(deleted_at.is_some(), "deleted_at should be populated");
    }

    #[test]
    fn test_delete_custom_food_keeps_diary_history() {
        let db = test_db();
        seed_core_nutrients(&db);
        let food_id = db
            .create_custom_food("Cascade Bar", 100.0, 10.0, 10.0, 5.0)
            .unwrap();
        let today = Local::now().date_naive();
        db.add_diary_entry(today, "Breakfast", food_id, 1.0, Some("g"), 100.0)
            .unwrap();

        assert!(db.delete_custom_food(food_id).unwrap());

        let entries = db.get_diary_entries(today).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].food_name, "Cascade Bar");
        assert_eq!(entries[0].calories, Some(100.0));
        assert_eq!(db.food_count(), 0);
    }

    #[test]
    fn test_soft_delete_meal_tombstones_entries_and_meal_row() {
        let mut db = test_db();
        seed_core_nutrients(&db);
        let food_id = db
            .create_custom_food("Tomb Bar", 100.0, 10.0, 10.0, 5.0)
            .unwrap();
        let today = Local::now().date_naive();
        db.add_diary_entry(today, "Breakfast", food_id, 1.0, Some("g"), 100.0)
            .unwrap();
        db.add_diary_entry(today, "Breakfast", food_id, 2.0, Some("g"), 200.0)
            .unwrap();
        db.ensure_daily_meals(today).unwrap(); // writes the day's meal rows
        let date_str = today.format("%Y-%m-%d").to_string();

        let entry_updated_before: String = db.conn.query_row(
            "SELECT updated_at FROM diary_entries WHERE date = ?1 AND meal = 'Breakfast' LIMIT 1",
            params![date_str],
            |row| row.get(0),
        ).unwrap();
        let meal_updated_before: String = db
            .conn
            .query_row(
                "SELECT updated_at FROM daily_meals WHERE date = ?1 AND meal_name = 'Breakfast'",
                params![date_str],
                |row| row.get(0),
            )
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));

        db.soft_delete_meal(today, "Breakfast").unwrap();

        // Display query (get_diary_entries) filters deleted_at IS NULL —
        // the entries must vanish from the API.
        assert!(
            db.get_diary_entries(today).unwrap().is_empty(),
            "soft-deleted entries must not surface"
        );

        let entries_with_tombstone: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM diary_entries
             WHERE date = ?1 AND meal = 'Breakfast' AND deleted_at IS NOT NULL",
                params![date_str],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            entries_with_tombstone, 2,
            "both diary_entries rows must be tombstoned"
        );

        let meal_with_tombstone: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM daily_meals
             WHERE date = ?1 AND meal_name = 'Breakfast' AND deleted_at IS NOT NULL",
                params![date_str],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            meal_with_tombstone, 1,
            "daily_meals row must be tombstoned (not hard-deleted)"
        );

        let entry_updated_after: String = db.conn.query_row(
            "SELECT updated_at FROM diary_entries WHERE date = ?1 AND meal = 'Breakfast' LIMIT 1",
            params![date_str],
            |row| row.get(0),
        ).unwrap();
        let meal_updated_after: String = db
            .conn
            .query_row(
                "SELECT updated_at FROM daily_meals WHERE date = ?1 AND meal_name = 'Breakfast'",
                params![date_str],
                |row| row.get(0),
            )
            .unwrap();
        assert!(
            entry_updated_after > entry_updated_before,
            "diary_entries.updated_at must bump: {} -> {}",
            entry_updated_before,
            entry_updated_after
        );
        assert!(
            meal_updated_after > meal_updated_before,
            "daily_meals.updated_at must bump: {} -> {}",
            meal_updated_before,
            meal_updated_after
        );
    }

    #[test]
    fn test_soft_deleted_custom_food_hidden_from_search() {
        let db = test_db();
        seed_core_nutrients(&db);
        let id = db
            .create_custom_food("zorkbar snack", 100.0, 10.0, 10.0, 5.0)
            .unwrap();

        let before = db.search_foods("zorkbar", 10);
        assert!(
            before.iter().any(|(fid, _, _)| *fid == id),
            "newly-created custom food should be searchable"
        );

        db.delete_custom_food(id).unwrap();

        let after = db.search_foods("zorkbar", 10);
        assert!(
            !after.iter().any(|(fid, _, _)| *fid == id),
            "search should exclude tombstoned custom foods"
        );
    }

    #[test]
    fn local_search_takes_apostrophes_and_query_words() {
        // Bare in an FTS5 query, "children's" and an upper-case AND are
        // syntax: the query failed and fell back to a LIKE that only
        // matches from the start of the name, so a word out of order
        // found nothing.
        let db = test_db();
        seed_core_nutrients(&db);
        let cereal = db
            .create_custom_food("Children's cereal, toasted", 380.0, 8.0, 84.0, 3.0)
            .unwrap();
        let juice = db
            .create_custom_food("Orange and grapefruit juice", 45.0, 0.6, 10.0, 0.1)
            .unwrap();
        db.rebuild_fts_index().unwrap();

        let ids = |q: &str| -> Vec<i64> {
            db.search_foods(q, 10)
                .into_iter()
                .map(|(id, _, _)| id)
                .collect()
        };
        assert_eq!(ids("cereal children's"), vec![cereal]);
        assert_eq!(ids("juice AND orange"), vec![juice]);
        assert!(ids("'''").is_empty());
    }

    #[test]
    fn test_soft_deleted_custom_food_hidden_from_frequent_foods() {
        let db = test_db();
        seed_core_nutrients(&db);
        let id = db
            .create_custom_food("Frequent Bar", 100.0, 10.0, 10.0, 5.0)
            .unwrap();
        let today = Local::now().date_naive();
        for _ in 0..3 {
            db.add_diary_entry(today, "Breakfast", id, 1.0, Some("g"), 100.0)
                .unwrap();
        }
        // Sanity: it shows up in frequents before deletion
        let before = db.frequent_foods(10);
        assert!(before.iter().any(|(fid, _, _)| *fid == id));

        db.delete_custom_food(id).unwrap();

        let after = db.frequent_foods(10);
        assert!(
            !after.iter().any(|(fid, _, _)| *fid == id),
            "frequent_foods should exclude tombstoned customs"
        );
    }

    #[test]
    fn test_rebuild_fts_skips_tombstoned_custom_foods() {
        // Full FTS rebuild must not re-index tombstones, otherwise
        // a restart would resurrect deleted customs in search.
        let db = test_db();
        seed_core_nutrients(&db);
        let live_id = db
            .create_custom_food("Living Bar", 100.0, 10.0, 10.0, 5.0)
            .unwrap();
        let dead_id = db
            .create_custom_food("Dead Bar", 100.0, 10.0, 10.0, 5.0)
            .unwrap();
        db.delete_custom_food(dead_id).unwrap();

        db.rebuild_fts_index().unwrap();

        let living = db.search_foods("living", 10);
        assert_eq!(living.len(), 1, "living food should still be searchable");
        assert_eq!(living[0].0, live_id);

        let dead = db.search_foods("dead", 10);
        assert!(dead.is_empty(), "tombstoned food should not be re-indexed");
    }

    #[test]
    fn test_create_custom_food_auto_populates_updated_at() {
        let db = test_db();
        seed_core_nutrients(&db);
        let id = db
            .create_custom_food("Fresh Bar", 100.0, 10.0, 10.0, 5.0)
            .unwrap();
        let updated_at: String = db
            .conn
            .query_row(
                "SELECT updated_at FROM foods WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_ne!(updated_at, "1970-01-01T00:00:00Z");
        // Should look like an ISO-8601 timestamp
        assert!(updated_at.starts_with("20"), "got: {updated_at}");
    }

    #[test]
    fn diary_entries_can_reference_unknown_food_id() {
        let db = test_db();
        db.conn
            .execute(
                "INSERT INTO diary_entries
                    (date, meal, food_id, serving_qty, serving_unit,
                     gram_weight, created_at)
                 VALUES ('2026-04-15', 'Breakfast', 999999, 1.0, 'g',
                         100.0, '2026-04-15T10:00:00Z')",
                [],
            )
            .unwrap();
        let count: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM diary_entries WHERE food_id = 999999",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn get_diary_entries_renders_unknown_food_with_placeholder() {
        // The UI path for an entry whose food_id doesn't resolve in
        // the local foods table. Placeholder format: "Food #<id>".
        let db = test_db();
        let today = Local::now().date_naive();
        let date_str = today.format("%Y-%m-%d").to_string();
        db.conn
            .execute(
                "INSERT INTO diary_entries
                    (date, meal, food_id, serving_qty, serving_unit,
                     gram_weight, created_at)
                 VALUES (?1, 'Snacks', 824142, 1.0, 'g', 50.0,
                         '2026-04-15T10:00:00Z')",
                params![date_str],
            )
            .unwrap();
        let entries = db.get_diary_entries(today).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].food_id, 824142);
        assert_eq!(entries[0].food_name, "Food #824142");
        // Unknown until the corresponding food data is imported.
        assert_eq!(entries[0].calories, None);
        assert_eq!(entries[0].protein, None);
    }

    #[test]
    fn missing_food_ids_detected_for_healing() {
        let db = test_db();
        let today = Local::now().date_naive();
        let date_str = today.format("%Y-%m-%d").to_string();

        // Insert a diary entry referencing a food that doesn't exist locally
        db.conn
            .execute(
                "INSERT INTO diary_entries
                    (date, meal, food_id, serving_qty, gram_weight, created_at)
                 VALUES (?1, 'Lunch', 999888, 1.0, 100.0, '2026-04-17T10:00:00Z')",
                params![date_str],
            )
            .unwrap();

        // Also insert one referencing a food that DOES exist (seed_test_food)
        let known_id = seed_test_food(&db);
        db.add_diary_entry(today, "Breakfast", known_id, 1.0, Some("g"), 100.0)
            .unwrap();

        // Query for missing food_ids (same SQL as heal_missing_foods)
        let missing: Vec<i64> = db
            .conn
            .prepare(
                "SELECT DISTINCT de.food_id
                 FROM diary_entries de
                 LEFT JOIN foods f ON f.id = de.food_id
                 WHERE f.id IS NULL AND de.food_id > 0 AND de.deleted_at IS NULL",
            )
            .unwrap()
            .query_map([], |row| row.get::<_, i64>(0))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();

        assert_eq!(missing, vec![999888], "should find the unknown food_id");
        // Known food should NOT appear in the missing list
        assert!(!missing.contains(&known_id));
    }

    #[test]
    fn healed_food_resolves_placeholder_in_diary() {
        // After a food is cached locally (simulating what
        // fetch_and_cache does), diary entries that previously showed
        // "Food #N" should now show the real description.
        let db = test_db();
        seed_core_nutrients(&db);
        let today = Local::now().date_naive();
        let date_str = today.format("%Y-%m-%d").to_string();

        // Insert a diary entry for food 777777 which doesn't exist yet
        db.conn
            .execute(
                "INSERT INTO diary_entries
                    (date, meal, food_id, serving_qty, gram_weight, created_at)
                 VALUES (?1, 'Dinner', 777777, 1.0, 200.0, '2026-04-17T10:00:00Z')",
                params![date_str],
            )
            .unwrap();

        // Before healing: shows placeholder
        let before = db.get_diary_entries(today).unwrap();
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].food_name, "Food #777777");

        // Simulate what fetch_and_cache does: insert the food row locally
        db.conn
            .execute(
                "INSERT INTO foods (id, description, is_custom, is_recipe,
                                    updated_at)
                 VALUES (777777, 'Grilled Salmon Fillet', 0, 0,
                         strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
                [],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO food_nutrients (food_id, nutrient_id, amount)
                 VALUES (777777, 1008, 208.0)",
                [],
            )
            .unwrap();

        // After healing: shows real name + macros
        let after = db.get_diary_entries(today).unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].food_name, "Grilled Salmon Fillet");
        let scale = 200.0 / 100.0;
        assert!(
            (after[0].calories.unwrap() - 208.0 * scale).abs() < 0.1,
            "macros should calculate from the healed food row"
        );
    }

    #[test]
    fn get_diary_entries_still_renders_known_food_name() {
        // Regression guard: the LEFT JOIN must not accidentally
        // hide known foods behind the COALESCE placeholder.
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();
        db.add_diary_entry(today, "Breakfast", food_id, 1.0, Some("g"), 100.0)
            .unwrap();
        let entries = db.get_diary_entries(today).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].food_name, "Test Chicken Breast");
        assert!(
            !entries[0].food_name.starts_with("Food #"),
            "known foods must show their real name, got: {}",
            entries[0].food_name
        );
    }

    #[test]
    fn data_version_moves_on_cross_connection_writes() {
        use std::fs;
        // Test-only ephemeral db dir; no secrets land here.
        // nosemgrep: rust.lang.security.temp-dir.temp-dir
        let tmp = std::env::temp_dir();
        let tmp_dir = tmp.join(format!("nutriterm-data-version-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).unwrap();

        let db_a = Database::open(Some(&tmp_dir)).unwrap();
        seed_core_nutrients(&db_a);
        let baseline = db_a.data_version();

        // Open a second connection on the same file and commit a
        // write. The actual insert doesn't matter — any committed
        // transaction on another connection bumps data_version.
        {
            let db_b = Database::open(Some(&tmp_dir)).unwrap();
            db_b.create_custom_food("Cross-conn Food", 100.0, 10.0, 10.0, 5.0)
                .unwrap();
        }

        let after = db_a.data_version();
        assert!(
            after > baseline,
            "data_version on A should advance after B commits (baseline={baseline}, after={after})"
        );

        // Cleanup. Ignore errors — temp dir.
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn data_version_does_not_move_on_own_writes() {
        // Sanity check the PRAGMA semantics we rely on: a write on
        // THIS connection must not bump its own data_version. If
        // that ever changed, App::tick would start refreshing on
        // every local keystroke.
        let db = test_db();
        seed_core_nutrients(&db);
        let baseline = db.data_version();

        db.create_custom_food("Own-write Food", 100.0, 10.0, 10.0, 5.0)
            .unwrap();

        assert_eq!(
            db.data_version(),
            baseline,
            "data_version must not move for writes on the same connection"
        );
    }

    #[test]
    fn test_usda_food_insert_does_not_touch_updated_at() {
        // Import path guard: the foods touch trigger is gated on
        // is_custom=1 so USDA imports (which insert 840K rows) don't
        // pay the UPDATE cost per row. A non-custom insert should
        // leave updated_at at its DEFAULT sentinel.
        let db = test_db();
        db.conn
            .execute(
                "INSERT INTO foods (id, description, is_custom, is_recipe) VALUES (42, 'USDA Food', 0, 0)",
                [],
            )
            .unwrap();
        let updated_at: String = db
            .conn
            .query_row("SELECT updated_at FROM foods WHERE id = 42", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(updated_at, "1970-01-01T00:00:00Z");
    }

    #[test]
    fn test_multiple_weight_entries() {
        let db = test_db();
        let today = Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap();

        db.log_weight(yesterday, 81.0, None).unwrap();
        db.log_weight(today, 80.5, None).unwrap();

        let entries = db.weight_entries(7).unwrap();
        assert_eq!(entries.len(), 2);
        // Should be ordered by date
        assert_eq!(entries[0].0, yesterday);
        assert_eq!(entries[1].0, today);
    }

    #[test]
    fn test_profile_macro_split_persistence() {
        let db = test_db();

        let profile = UserProfile {
            protein_pct: 40,
            carbs_pct: 30,
            fat_pct: 30,
            ..Default::default()
        };
        db.save_profile(&profile).unwrap();

        let loaded = db.get_profile().unwrap();
        assert_eq!(loaded.protein_pct, 40);
        assert_eq!(loaded.carbs_pct, 30);
        assert_eq!(loaded.fat_pct, 30);
    }

    #[test]
    fn test_diary_entries_ordered_by_meal() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();

        // Add in reverse order
        db.add_diary_entry(today, "Snacks", food_id, 1.0, None, 50.0)
            .unwrap();
        db.add_diary_entry(today, "Breakfast", food_id, 1.0, None, 100.0)
            .unwrap();
        db.add_diary_entry(today, "Dinner", food_id, 1.0, None, 150.0)
            .unwrap();

        let entries = db.get_diary_entries(today).unwrap();
        assert_eq!(entries.len(), 3);
        // Should be ordered by meal sort_order (Breakfast=0, Dinner=2, Snacks=3)
        assert_eq!(entries[0].meal, "Breakfast");
        assert_eq!(entries[1].meal, "Dinner");
        assert_eq!(entries[2].meal, "Snacks");
    }

    #[test]
    fn test_empty_date_returns_no_entries() {
        let db = test_db();
        let today = Local::now().date_naive();
        let entries = db.get_diary_entries(today).unwrap();
        assert!(entries.is_empty());

        let totals = db.daily_macro_totals(today).unwrap();
        assert!((totals.calories - 0.0).abs() < 0.01);
    }

    #[test]
    fn test_water_tracking() {
        let db = test_db();
        let today = Local::now().date_naive();

        // No water logged
        assert_eq!(db.daily_water(today), 0);

        // Log 250ml
        db.log_water(today, 250).unwrap();
        assert_eq!(db.daily_water(today), 250);

        // Log another 500ml
        db.log_water(today, 500).unwrap();
        assert_eq!(db.daily_water(today), 750);

        // Undo last entry
        let undone = db.undo_last_water(today).unwrap();
        assert_eq!(undone, Some(500));
        assert_eq!(db.daily_water(today), 250);

        // Undo again
        let undone = db.undo_last_water(today).unwrap();
        assert_eq!(undone, Some(250));
        assert_eq!(db.daily_water(today), 0);

        // Undo on empty returns None
        let undone = db.undo_last_water(today).unwrap();
        assert_eq!(undone, None);
    }

    #[test]
    fn test_water_trend() {
        let db = test_db();
        let today = Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap();

        db.log_water(yesterday, 2000).unwrap();
        db.log_water(today, 500).unwrap();
        db.log_water(today, 750).unwrap();

        let trend = db.daily_water_trend(7).unwrap();
        assert_eq!(trend.len(), 2);
        assert_eq!(trend[0].0, yesterday);
        assert_eq!(trend[0].1, 2000);
        assert_eq!(trend[1].0, today);
        assert_eq!(trend[1].1, 1250); // 500 + 750
    }

    // ── Nutrient Targets ──

    #[test]
    fn test_custom_target_crud() {
        let db = test_db();

        // No custom target initially
        assert!(db.get_custom_target(1008).is_none());

        // Set custom target
        assert!(db.set_custom_target(1008, Some(2000.0), Some(3000.0)));
        let target = db.get_custom_target(1008).unwrap();
        assert!((target.0.unwrap() - 2000.0).abs() < 0.01);
        assert!((target.1.unwrap() - 3000.0).abs() < 0.01);

        // Update custom target
        assert!(db.set_custom_target(1008, Some(2500.0), None));
        let target = db.get_custom_target(1008).unwrap();
        assert!((target.0.unwrap() - 2500.0).abs() < 0.01);
        assert!(target.1.is_none());

        // Delete custom target
        db.delete_custom_target(1008);
        assert!(db.get_custom_target(1008).is_none());
    }

    #[test]
    fn test_custom_target_rda_only() {
        let db = test_db();
        assert!(db.set_custom_target(1003, Some(50.0), None));
        let target = db.get_custom_target(1003).unwrap();
        assert!((target.0.unwrap() - 50.0).abs() < 0.01);
        assert!(target.1.is_none());
    }

    #[test]
    fn test_custom_target_ul_only() {
        let db = test_db();
        assert!(db.set_custom_target(1003, None, Some(200.0)));
        let target = db.get_custom_target(1003).unwrap();
        assert!(target.0.is_none());
        assert!((target.1.unwrap() - 200.0).abs() < 0.01);
    }

    #[test]
    fn test_delete_all_custom_targets() {
        let db = test_db();
        db.set_custom_target(1003, Some(50.0), None);
        db.set_custom_target(1004, Some(65.0), Some(100.0));
        db.set_custom_target(1005, None, Some(300.0));

        db.delete_all_custom_targets();
        assert!(db.get_custom_target(1003).is_none());
        assert!(db.get_custom_target(1004).is_none());
        assert!(db.get_custom_target(1005).is_none());
    }

    #[test]
    fn test_delete_nonexistent_target_is_noop() {
        let db = test_db();
        // Should not panic
        db.delete_custom_target(9999);
        db.delete_all_custom_targets();
    }

    // ── Sleep Tracking ──

    #[test]
    fn test_sleep_logging() {
        let db = test_db();
        let today = Local::now().date_naive();

        // No sleep logged
        assert!(db.get_sleep(today).is_none());

        // Log sleep
        db.log_sleep(today, 7.5).unwrap();
        assert!((db.get_sleep(today).unwrap() - 7.5).abs() < 0.01);

        // Update sleep (upsert)
        db.log_sleep(today, 8.0).unwrap();
        assert!((db.get_sleep(today).unwrap() - 8.0).abs() < 0.01);
    }

    #[test]
    fn test_delete_sleep_clears_entry_and_re_log_revives_it() {
        let db = test_db();
        let today = Local::now().date_naive();

        db.log_sleep(today, 7.5).unwrap();
        assert!(db.get_sleep(today).is_some());

        db.delete_sleep(today).unwrap();
        assert!(db.get_sleep(today).is_none());
        let entries = db.sleep_entries(7).unwrap();
        assert!(entries.iter().all(|(d, _)| *d != today));

        // Re-logging the same date un-deletes via the upsert.
        db.log_sleep(today, 8.0).unwrap();
        assert!((db.get_sleep(today).unwrap() - 8.0).abs() < 0.01);
    }

    #[test]
    fn test_delete_weight_clears_entry() {
        let db = test_db();
        let today = Local::now().date_naive();

        db.log_weight(today, 80.0, None).unwrap();
        assert!(db.get_weight(today).is_some());

        db.delete_weight(today).unwrap();
        assert!(db.get_weight(today).is_none());
        let entries = db.weight_entries(7).unwrap();
        assert!(entries.iter().all(|(d, _)| *d != today));
    }

    #[test]
    fn test_delete_body_fat_clears_entry() {
        let db = test_db();
        let today = Local::now().date_naive();

        db.log_body_fat(today, 18.5, None).unwrap();
        assert!(db.get_body_fat(today).is_some());

        db.delete_body_fat(today).unwrap();
        assert!(db.get_body_fat(today).is_none());
        let entries = db.body_fat_entries(7).unwrap();
        assert!(entries.iter().all(|(d, _)| *d != today));
    }

    fn raw_count(db: &Database, sql: &str) -> i64 {
        db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn soft_delete_weight_preserves_row_with_deleted_at() {
        let db = test_db();
        let today = Local::now().date_naive();
        db.log_weight(today, 80.0, None).unwrap();
        db.delete_weight(today).unwrap();
        assert_eq!(
            raw_count(&db, "SELECT COUNT(*) FROM weight_log"),
            1,
            "deleted weight row must remain in place for recovery"
        );
        assert_eq!(
            raw_count(
                &db,
                "SELECT COUNT(*) FROM weight_log WHERE deleted_at IS NOT NULL"
            ),
            1,
            "weight_log.deleted_at must be set after delete_weight"
        );
    }

    #[test]
    fn soft_delete_sleep_preserves_row_with_deleted_at() {
        let db = test_db();
        let today = Local::now().date_naive();
        db.log_sleep(today, 7.5).unwrap();
        db.delete_sleep(today).unwrap();
        assert_eq!(raw_count(&db, "SELECT COUNT(*) FROM sleep_log"), 1);
        assert_eq!(
            raw_count(
                &db,
                "SELECT COUNT(*) FROM sleep_log WHERE deleted_at IS NOT NULL"
            ),
            1,
        );
    }

    #[test]
    fn soft_delete_body_fat_preserves_row_with_deleted_at() {
        let db = test_db();
        let today = Local::now().date_naive();
        db.log_body_fat(today, 18.5, None).unwrap();
        db.delete_body_fat(today).unwrap();
        assert_eq!(raw_count(&db, "SELECT COUNT(*) FROM body_fat_log"), 1);
        assert_eq!(
            raw_count(
                &db,
                "SELECT COUNT(*) FROM body_fat_log WHERE deleted_at IS NOT NULL"
            ),
            1,
        );
    }

    #[test]
    fn soft_delete_diary_entry_preserves_row_with_deleted_at() {
        let db = test_db();
        let today = Local::now().date_naive();
        db.conn()
            .execute(
                "INSERT INTO foods (id, description, is_custom, updated_at) \
                 VALUES (9999, 'Test food', 0, '1970-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
        let entry_id = db
            .add_diary_entry(today, "Lunch", 9999, 1.0, None, 100.0)
            .unwrap();
        db.delete_diary_entry(entry_id).unwrap();
        assert_eq!(
            raw_count(
                &db,
                &format!("SELECT COUNT(*) FROM diary_entries WHERE id = {}", entry_id)
            ),
            1,
            "deleted diary entry must remain for recovery"
        );
        assert_eq!(
            raw_count(
                &db,
                &format!(
                    "SELECT COUNT(*) FROM diary_entries \
                     WHERE id = {} AND deleted_at IS NOT NULL",
                    entry_id
                )
            ),
            1,
            "diary_entries.deleted_at must be set after delete_diary_entry"
        );
    }

    #[test]
    fn soft_delete_then_re_log_revives_row_for_weight() {
        let db = test_db();
        let today = Local::now().date_naive();
        db.log_weight(today, 80.0, None).unwrap();
        db.delete_weight(today).unwrap();
        db.log_weight(today, 81.0, None).unwrap();
        let live = raw_count(
            &db,
            "SELECT COUNT(*) FROM weight_log WHERE deleted_at IS NULL",
        );
        assert_eq!(live, 1, "re-log must clear deleted_at");
        assert!((db.get_weight(today).unwrap() - 81.0).abs() < 0.01);
    }

    #[test]
    fn soft_delete_then_re_log_revives_row_for_body_fat() {
        let db = test_db();
        let today = Local::now().date_naive();
        db.log_body_fat(today, 18.0, None).unwrap();
        db.delete_body_fat(today).unwrap();
        db.log_body_fat(today, 19.0, None).unwrap();
        let live = raw_count(
            &db,
            "SELECT COUNT(*) FROM body_fat_log WHERE deleted_at IS NULL",
        );
        assert_eq!(live, 1);
        assert!((db.get_body_fat(today).unwrap() - 19.0).abs() < 0.01);
    }

    #[test]
    fn test_sleep_different_dates() {
        let db = test_db();
        let today = Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap();

        db.log_sleep(yesterday, 6.5).unwrap();
        db.log_sleep(today, 8.0).unwrap();

        assert!((db.get_sleep(yesterday).unwrap() - 6.5).abs() < 0.01);
        assert!((db.get_sleep(today).unwrap() - 8.0).abs() < 0.01);
    }

    #[test]
    fn test_sleep_entries_returns_chronological_range() {
        let db = test_db();
        let today = Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap();

        db.log_sleep(today, 8.0).unwrap();
        db.log_sleep(yesterday, 7.0).unwrap();

        let entries = db.sleep_entries(7).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, yesterday);
        assert!((entries[0].1 - 7.0).abs() < 0.01);
        assert_eq!(entries[1].0, today);
        assert!((entries[1].1 - 8.0).abs() < 0.01);
    }

    #[test]
    fn test_body_fat_entries_returns_chronological_range() {
        let db = test_db();
        let today = Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap();

        db.log_body_fat(today, 18.5, None).unwrap();
        db.log_body_fat(yesterday, 19.1, None).unwrap();

        let entries = db.body_fat_entries(7).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, yesterday);
        assert!((entries[0].1 - 19.1).abs() < 0.01);
        assert_eq!(entries[1].0, today);
        assert!((entries[1].1 - 18.5).abs() < 0.01);
    }

    // ── Daily Notes ──

    #[test]
    fn test_notes_crud() {
        let db = test_db();
        let today = Local::now().date_naive();

        // No note initially
        assert!(db.get_note(today).is_none());

        // Save note
        db.save_note(today, "Felt great today").unwrap();
        assert_eq!(db.get_note(today).unwrap(), "Felt great today");

        // Update note
        db.save_note(today, "Updated note").unwrap();
        assert_eq!(db.get_note(today).unwrap(), "Updated note");

        // Delete note by saving empty string
        db.save_note(today, "").unwrap();
        assert!(db.get_note(today).is_none());
    }

    #[test]
    fn test_note_whitespace_only_deletes() {
        let db = test_db();
        let today = Local::now().date_naive();

        db.save_note(today, "Some note").unwrap();
        db.save_note(today, "   ").unwrap();
        assert!(db.get_note(today).is_none());
    }

    // ── Clone Day (destructive) / Copy Day (overlay) ──

    #[test]
    fn clone_day_copies_entries_from_empty_target() {
        // Baseline: cloning into an empty target. Same shape as the
        // previous `test_clone_day` — there's nothing destructive to
        // observe yet because the target had nothing to erase.
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();
        let tomorrow = today.succ_opt().unwrap();

        db.add_diary_entry(today, "Breakfast", food_id, 1.0, Some("100g"), 100.0)
            .unwrap();
        db.add_diary_entry(today, "Lunch", food_id, 2.0, Some("200g"), 200.0)
            .unwrap();

        let count = db.clone_day(today, tomorrow).unwrap();
        assert_eq!(count, 2);

        let entries = db.get_diary_entries(tomorrow).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].meal, "Breakfast");
        assert_eq!(entries[1].meal, "Lunch");
        assert!((entries[0].gram_weight - 100.0).abs() < 0.01);
        assert!((entries[1].gram_weight - 200.0).abs() < 0.01);
    }

    #[test]
    fn clone_day_replaces_existing_target_entries() {
        // The destructive semantic that distinguishes Clone from Copy.
        // Pre-fix: clone_day APPENDED source entries onto whatever was
        // already there, so cloning a 2-entry day onto a 3-entry day
        // ended with 5 entries — confusing for an operation labeled
        // "Clone." Now clone_day clears target first.
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();
        let tomorrow = today.succ_opt().unwrap();

        // Source: yesterday has 2 entries.
        db.add_diary_entry(today, "Breakfast", food_id, 1.0, Some("100g"), 100.0)
            .unwrap();
        db.add_diary_entry(today, "Lunch", food_id, 2.0, Some("200g"), 200.0)
            .unwrap();

        // Target: tomorrow already has 3 different entries.
        db.add_diary_entry(tomorrow, "Dinner", food_id, 3.0, Some("300g"), 300.0)
            .unwrap();
        db.add_diary_entry(tomorrow, "Snacks", food_id, 4.0, Some("400g"), 400.0)
            .unwrap();
        db.add_diary_entry(tomorrow, "Dinner", food_id, 5.0, Some("500g"), 500.0)
            .unwrap();

        let count = db.clone_day(today, tomorrow).unwrap();
        assert_eq!(count, 2, "reports source entry count, not pre-clear count");

        let entries = db.get_diary_entries(tomorrow).unwrap();
        assert_eq!(
            entries.len(),
            2,
            "target's 3 prior entries must be erased — only source's 2 remain"
        );
        let meals: Vec<&str> = entries.iter().map(|e| e.meal.as_str()).collect();
        assert!(meals.contains(&"Breakfast"));
        assert!(meals.contains(&"Lunch"));
        assert!(!meals.contains(&"Dinner"), "target's Dinner must be erased");
        assert!(!meals.contains(&"Snacks"), "target's Snacks must be erased");
    }

    #[test]
    fn clone_day_from_an_empty_day_leaves_the_target_alone() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();
        let tomorrow = today.succ_opt().unwrap();
        db.add_diary_entry(tomorrow, "Dinner", food_id, 1.0, Some("100g"), 100.0)
            .unwrap();

        assert_eq!(db.clone_day(today, tomorrow).unwrap(), 0);

        let entries = db.get_diary_entries(tomorrow).unwrap();
        assert_eq!(entries.len(), 1, "an empty source must not wipe the target");
        assert_eq!(entries[0].meal, "Dinner");
    }

    #[test]
    fn clone_day_that_fails_part_way_leaves_the_target_as_it_was() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();
        let tomorrow = today.succ_opt().unwrap();
        db.add_diary_entry(today, "Breakfast", food_id, 1.0, Some("100g"), 100.0)
            .unwrap();
        db.add_diary_entry(tomorrow, "Dinner", food_id, 2.0, Some("200g"), 200.0)
            .unwrap();
        db.add_activity(tomorrow, "Run", 300, true).unwrap();
        db.ensure_daily_meals(tomorrow).unwrap(); // meal rows the clear could lose
        let meals_before = db.get_daily_meals(tomorrow).unwrap().len();
        let live_meals = |db: &Database| -> i64 {
            db.conn()
                .query_row(
                    "SELECT COUNT(*) FROM daily_meals WHERE date = ?1 AND deleted_at IS NULL",
                    params![tomorrow.format("%Y-%m-%d").to_string()],
                    |row| row.get(0),
                )
                .unwrap()
        };
        assert!(meals_before > 0);
        // Make the copy step fail after the clear has run.
        db.conn()
            .execute_batch(&format!(
                "CREATE TEMP TRIGGER fail_copy BEFORE INSERT ON diary_entries
                 WHEN NEW.date = '{}'
                 BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
                tomorrow.format("%Y-%m-%d")
            ))
            .unwrap();

        assert!(db.clone_day(today, tomorrow).is_err());

        let entries = db.get_diary_entries(tomorrow).unwrap();
        assert_eq!(entries.len(), 1, "the clear must roll back with the copy");
        assert_eq!(entries[0].meal, "Dinner");
        assert_eq!(db.daily_activities(tomorrow).len(), 1);
        assert_eq!(
            live_meals(&db),
            meals_before as i64,
            "meal slots must survive too"
        );
    }

    #[test]
    fn copy_day_appends_to_existing_target() {
        // Counterpart: copy_day preserves existing target entries and
        // adds source on top. This is the behavior `clone_day` used to
        // have — split out into the new function so the UI can offer
        // both modes deliberately.
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();
        let tomorrow = today.succ_opt().unwrap();

        db.add_diary_entry(today, "Breakfast", food_id, 1.0, Some("100g"), 100.0)
            .unwrap();
        db.add_diary_entry(today, "Lunch", food_id, 2.0, Some("200g"), 200.0)
            .unwrap();

        db.add_diary_entry(tomorrow, "Dinner", food_id, 3.0, Some("300g"), 300.0)
            .unwrap();

        let count = db.copy_day(today, tomorrow).unwrap();
        assert_eq!(count, 2);

        let entries = db.get_diary_entries(tomorrow).unwrap();
        assert_eq!(
            entries.len(),
            3,
            "Copy must preserve target's Dinner alongside the 2 new source rows"
        );
        let meals: Vec<&str> = entries.iter().map(|e| e.meal.as_str()).collect();
        assert!(meals.contains(&"Breakfast"));
        assert!(meals.contains(&"Lunch"));
        assert!(meals.contains(&"Dinner"));
    }

    #[test]
    fn copy_day_does_not_drop_target_meal_slots_missing_from_source() {
        // Regression test: a prior bug had clone_day soft-deleting all
        // target daily_meals before upserting source's — which dropped
        // any meal slot the user had configured on today that didn't
        // exist yesterday. Copy now respects existing target slots.
        let db = test_db();
        let today = Local::now().date_naive();
        let tomorrow = today.succ_opt().unwrap();

        // Source meals: only Breakfast, Lunch
        db.set_daily_meal_order(today, &["Breakfast".into(), "Lunch".into()])
            .unwrap();
        // Target meals: Breakfast, Lunch, BedtimeSnack (custom)
        db.add_daily_meal(tomorrow, "BedtimeSnack").unwrap();

        let _ = db.copy_day(today, tomorrow).unwrap();

        let target_meals = db.get_daily_meals(tomorrow).unwrap();
        assert!(
            target_meals.contains(&"BedtimeSnack".to_string()),
            "target-only meal slot must survive an overlay copy; got {:?}",
            target_meals
        );
    }

    #[test]
    fn test_clone_empty_day() {
        let db = test_db();
        let today = Local::now().date_naive();
        let tomorrow = today.succ_opt().unwrap();

        let count = db.clone_day(today, tomorrow).unwrap();
        assert_eq!(count, 0);
    }

    // ── Daily Meals ──

    #[test]
    fn explicit_meals_also_show_unlisted_entries_without_writing_on_read() {
        let db = test_db();
        let day = Local::now().date_naive();
        db.add_daily_meal(day, "Late Snack").unwrap();
        db.add_diary_entry(day, "Late snack", 42, 1.0, None, 50.0)
            .unwrap();
        let writes = db.total_changes();
        let slots = db.get_daily_meals(day).unwrap();
        assert!(slots.ends_with(&["Late Snack".into(), "Late snack".into()]));
        assert_eq!(db.total_changes(), writes);
        assert!(db.rename_daily_meal(day, "Late snack", "Extra").unwrap());
        assert_eq!(db.get_diary_entries(day).unwrap()[0].meal, "Extra");
        assert_eq!(db.get_daily_meals(day).unwrap().last().unwrap(), "Extra");
    }

    #[test]
    fn looking_at_a_date_writes_no_meal_rows() {
        let db = test_db();
        let day = NaiveDate::from_ymd_opt(2026, 3, 14).unwrap();
        let rows = |db: &Database| -> i64 {
            db.conn
                .query_row("SELECT COUNT(*) FROM daily_meals", [], |r| r.get(0))
                .unwrap()
        };

        let shown = db.get_daily_meals(day).unwrap();
        assert_eq!(shown, db.get_meals().unwrap(), "the global template shows");
        assert_eq!(rows(&db), 0, "and nothing is written");

        // A change to the day's meals applies to the ones shown.
        db.remove_daily_meal(day, "Snacks").unwrap();
        let expected: Vec<String> = db
            .get_meals()
            .unwrap()
            .into_iter()
            .filter(|m| m != "Snacks")
            .collect();
        assert_eq!(db.get_daily_meals(day).unwrap(), expected);

        let other = NaiveDate::from_ymd_opt(2026, 3, 15).unwrap();
        seed_core_nutrients(&db);
        let food = db
            .create_custom_food("Oats", 380.0, 13.0, 67.0, 7.0)
            .unwrap();
        db.add_diary_entry(other, "Breakfast", food, 1.0, None, 40.0)
            .unwrap();
        db.add_diary_entry(other, "Pre-workout", food, 1.0, None, 40.0)
            .unwrap();
        let before = rows(&db);
        let mut with_extra = db.get_meals().unwrap();
        with_extra.push("Pre-workout".to_string());
        assert_eq!(db.get_daily_meals(other).unwrap(), with_extra);
        assert_eq!(
            rows(&db),
            before,
            "a day with entries writes nothing either"
        );

        // The first change writes what the day showed, so the extra
        // meal (and its entry) stays in view.
        assert!(db.add_daily_meal(other, "Supper").unwrap());
        with_extra.push("Supper".to_string());
        assert_eq!(db.get_daily_meals(other).unwrap(), with_extra);
    }

    #[test]
    fn copying_onto_an_unwritten_day_keeps_the_meals_it_showed() {
        let db = test_db();
        seed_core_nutrients(&db);
        let food = db
            .create_custom_food("Oats", 380.0, 13.0, 67.0, 7.0)
            .unwrap();
        let source = NaiveDate::from_ymd_opt(2026, 3, 14).unwrap();
        let target = NaiveDate::from_ymd_opt(2026, 3, 15).unwrap();
        db.add_diary_entry(source, "Breakfast", food, 1.0, None, 40.0)
            .unwrap();
        db.get_daily_meals(source).unwrap();
        db.remove_daily_meal(source, "Snacks").unwrap();

        let shown = db.get_daily_meals(target).unwrap();
        db.copy_day(source, target).unwrap();
        assert_eq!(db.get_daily_meals(target).unwrap(), shown);
    }

    #[test]
    fn test_daily_meals_initialized_from_global() {
        let db = test_db();
        let today = Local::now().date_naive();

        let meals = db.get_daily_meals(today).unwrap();
        assert_eq!(meals, vec!["Breakfast", "Lunch", "Dinner", "Snacks"]);
    }

    #[test]
    fn test_add_daily_meal() {
        let db = test_db();
        let today = Local::now().date_naive();

        // Initialize daily meals
        db.get_daily_meals(today).unwrap();

        // Add a new daily meal
        assert!(db.add_daily_meal(today, "Pre-workout").unwrap());
        let meals = db.get_daily_meals(today).unwrap();
        assert_eq!(meals.len(), 5);
        assert!(meals.contains(&"Pre-workout".to_string()));

        // Adding duplicate returns false
        assert!(!db.add_daily_meal(today, "Pre-workout").unwrap());
    }

    // ── Latest Weight ──

    #[test]
    fn test_latest_weight() {
        let db = test_db();

        // No weight logged
        assert!(db.latest_weight().is_none());

        let today = Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap();

        db.log_weight(yesterday, 81.0, None).unwrap();
        db.log_weight(today, 80.5, None).unwrap();

        let (date, weight) = db.latest_weight().unwrap();
        assert_eq!(date, today);
        assert!((weight - 80.5).abs() < 0.01);
    }

    #[test]
    fn test_body_fat_log_and_get() {
        let db = test_db();
        let today = Local::now().date_naive();
        assert!(db.get_body_fat(today).is_none());

        db.log_body_fat(today, 18.5, Some("skinfold")).unwrap();
        assert!((db.get_body_fat(today).unwrap() - 18.5).abs() < 0.01);

        // Upsert replaces, not duplicates.
        db.log_body_fat(today, 19.0, None).unwrap();
        assert!((db.get_body_fat(today).unwrap() - 19.0).abs() < 0.01);
    }

    #[test]
    fn test_latest_body_fat_on_or_before_carries_forward() {
        let db = test_db();
        let today = Local::now().date_naive();
        let three_days_ago = today - chrono::Duration::days(3);
        let five_days_ago = today - chrono::Duration::days(5);

        assert!(db.latest_body_fat_on_or_before(today).is_none());

        db.log_body_fat(five_days_ago, 20.0, None).unwrap();
        db.log_body_fat(three_days_ago, 19.2, None).unwrap();

        let (date, pct, written_on) = db.latest_body_fat_on_or_before(today).unwrap();
        assert_eq!(date, three_days_ago);
        assert!((pct - 19.2).abs() < 0.01);
        assert_eq!(written_on, today);

        let earlier = five_days_ago - chrono::Duration::days(1);
        assert!(db.latest_body_fat_on_or_before(earlier).is_none());
    }

    #[test]
    fn test_latest_weight_on_or_before_carries_forward() {
        let db = test_db();
        let today = Local::now().date_naive();
        let three_days_ago = today - chrono::Duration::days(3);
        let five_days_ago = today - chrono::Duration::days(5);

        // No entries → None.
        assert!(db.latest_weight_on_or_before(today).is_none());

        db.log_weight(five_days_ago, 80.0, None).unwrap();
        db.log_weight(three_days_ago, 79.5, None).unwrap();

        // Query for today: should return the most recent prior entry,
        // with a write-date of today (inserts run through the trigger).
        let (date, weight, written_on) = db.latest_weight_on_or_before(today).unwrap();
        assert_eq!(date, three_days_ago);
        assert!((weight - 79.5).abs() < 0.01);
        assert_eq!(written_on, today);

        // Query for the exact entry day: returns that day's entry.
        let (date, weight, _) = db.latest_weight_on_or_before(three_days_ago).unwrap();
        assert_eq!(date, three_days_ago);
        assert!((weight - 79.5).abs() < 0.01);

        // Query for a day before any entries: None.
        let earlier = five_days_ago - chrono::Duration::days(1);
        assert!(db.latest_weight_on_or_before(earlier).is_none());
    }

    // ── Dates With Entries ──

    #[test]
    fn test_dates_with_entries() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap();
        let week_ago = today - chrono::Duration::days(7);

        // No entries
        let dates = db.dates_with_entries(week_ago, today);
        assert!(dates.is_empty());

        // Add entries on two days
        db.add_diary_entry(yesterday, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        db.add_diary_entry(today, "Dinner", food_id, 1.0, None, 100.0)
            .unwrap();

        let dates = db.dates_with_entries(week_ago, today);
        assert_eq!(dates.len(), 2);
        assert!(dates.contains(&yesterday));
        assert!(dates.contains(&today));
    }

    // ── Frequent Foods ──

    #[test]
    fn test_frequent_foods() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();

        // No entries
        let freqs = db.frequent_foods(10);
        assert!(freqs.is_empty());

        // Add entries
        db.add_diary_entry(today, "Breakfast", food_id, 1.0, None, 100.0)
            .unwrap();
        db.add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();

        let freqs = db.frequent_foods(10);
        assert_eq!(freqs.len(), 1);
        assert_eq!(freqs[0].0, food_id);
        assert_eq!(freqs[0].1, "Test Chicken Breast");
    }

    // ── Nutrient Breakdown ──

    #[test]
    fn test_nutrient_breakdown_by_food() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();

        // No entries
        let breakdown = db.nutrient_breakdown_by_food(today, 1003);
        assert!(breakdown.is_empty());

        // 200g of test food → 62g protein
        db.add_diary_entry(today, "Lunch", food_id, 1.0, None, 200.0)
            .unwrap();

        let breakdown = db.nutrient_breakdown_by_food(today, 1003);
        assert_eq!(breakdown.len(), 1);
        assert_eq!(breakdown[0].0, "Test Chicken Breast");
        assert!((breakdown[0].1 - 62.0).abs() < 0.1);
    }

    // ── Search Foods ──

    #[test]
    fn test_search_foods() {
        let db = test_db();
        seed_test_food(&db);

        // LIKE prefix search: "Test C" matches "Test Chicken Breast"
        let results = db.search_foods("Test C", 10);
        assert!(!results.is_empty());
        assert_eq!(results[0].1, "Test Chicken Breast");

        // No results for unrelated query
        let results = db.search_foods("pizza", 10);
        assert!(results.is_empty());

        // Short query (< 2 chars) returns empty
        let results = db.search_foods("T", 10);
        assert!(results.is_empty());
    }

    #[test]
    fn search_foods_is_parameterised_against_classic_injection() {
        let db = test_db();
        seed_test_food(&db);

        // Each payload is a string that's syntactically valid SQL if
        // concatenated into a query, and would either drop a table or
        // return every row if executed unparameterised. Run each
        // through search_foods + verify the seeded row is still there
        // after.
        let payloads = [
            "'; DROP TABLE foods; --",
            "' OR 1=1 --",
            "'; UPDATE foods SET description = 'hacked'; --",
            "Test C'; DELETE FROM foods; --",
            "%' OR description LIKE '%",
            // SQLite-specific second-statement attempt.
            "Test; ATTACH DATABASE '/tmp/evil.db' AS evil; --",
            // Unicode + binary fuzzing — these can crash naive parsers.
            "Test\x00chicken",
            "Test\u{202E}drop",
            // Multi-byte heavy.
            "Test 🍌🥗",
        ];

        let count_before: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM foods", [], |r| r.get(0))
            .unwrap();
        let desc_before: String = db
            .conn
            .query_row(
                "SELECT description FROM foods WHERE description = 'Test Chicken Breast'",
                [],
                |r| r.get(0),
            )
            .expect("seeded row must exist before any search");

        for payload in &payloads {
            // The contract is "no panic, no SQL error escaping". We
            // don't assert the result shape — adversarial inputs can
            // legitimately return zero rows.
            let _ = db.search_foods(payload, 10);
        }

        // Table still has the same row count as before — no DROP, no
        // DELETE, no UPDATE landed.
        let count_after: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM foods", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            count_before, count_after,
            "row count changed — an injection payload mutated the foods table",
        );
        // Seeded row still has its original description (no UPDATE).
        let desc_after: String = db
            .conn
            .query_row(
                "SELECT description FROM foods WHERE description = 'Test Chicken Breast'",
                [],
                |r| r.get(0),
            )
            .expect("seeded row must still exist after adversarial searches");
        assert_eq!(desc_before, desc_after);
    }

    #[test]
    fn search_foods_with_pure_metachar_input_returns_no_panic() {
        // No alphanumeric content — the sanitiser strips everything
        // and the function returns an empty Vec. The point is the
        // closure that filters to alphanumeric + apostrophe can't be
        // tricked into producing an empty FTS5 MATCH expression that
        // then explodes the prepared statement (`MATCH ''` is a
        // syntax error in FTS5).
        let db = test_db();
        seed_test_food(&db);
        for q in &["!!!", "()()()", "***", "''''", "%%", "_%_"] {
            let results = db.search_foods(q, 10);
            // We don't pin emptiness — the LIKE fallback may match
            // depending on what `format!("{}%", q)` looks like. We
            // pin "no panic + table intact".
            let _ = results;
        }
        let count: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM foods", [], |r| r.get(0))
            .unwrap();
        assert!(count >= 1, "table emptied by a metachar query — leak");
    }

    // ── Food Sources ──

    #[test]
    fn test_food_sources() {
        let db = test_db();

        assert!(!db.has_source("sr_legacy"));

        let source_id = db
            .get_or_create_source("sr_legacy", "USDA SR Legacy", Some("1.0"))
            .unwrap();
        assert!(source_id > 0);

        // has_source checks for foods linked to the source, not just the source row
        assert!(!db.has_source("sr_legacy"));

        // Link a food to the source
        db.conn.execute(
            "INSERT INTO foods (id, description, is_custom, source_id) VALUES (99, 'Source Food', 0, ?1)",
            params![source_id],
        ).unwrap();
        assert!(db.has_source("sr_legacy"));

        // Same code returns same ID
        let id2 = db
            .get_or_create_source("sr_legacy", "USDA SR Legacy", None)
            .unwrap();
        assert_eq!(source_id, id2);

        let sources = db.list_sources().unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].0, "sr_legacy");
    }

    // ── Schema Has nutrient_targets Table ──

    #[test]
    fn test_schema_has_nutrient_targets_table() {
        let db = test_db();
        let tables: Vec<String> =
            {
                let mut stmt = db.conn.prepare(
                "SELECT name FROM sqlite_master WHERE type='table' AND name='nutrient_targets'"
            ).unwrap();
                stmt.query_map([], |row| row.get(0))
                    .unwrap()
                    .filter_map(|r| r.ok())
                    .collect()
            };
        assert!(tables.contains(&"nutrient_targets".to_string()));
    }

    // ── Get Weight for Specific Date ──

    #[test]
    fn test_get_weight_by_date() {
        let db = test_db();
        let today = Local::now().date_naive();

        assert!(db.get_weight(today).is_none());

        db.log_weight(today, 75.5, None).unwrap();
        assert!((db.get_weight(today).unwrap() - 75.5).abs() < 0.01);
    }

    // ── Nutrition Mode ──

    #[test]
    fn test_nutrition_mode_default() {
        let db = test_db();
        let profile = db.get_profile().unwrap();
        assert_eq!(profile.nutrition_mode, "macros");
    }

    #[test]
    fn test_nutrition_mode_persistence() {
        let db = test_db();
        let mut profile = db.get_profile().unwrap();
        profile.nutrition_mode = "targets".to_string();
        db.save_profile(&profile).unwrap();

        let loaded = db.get_profile().unwrap();
        assert_eq!(loaded.nutrition_mode, "targets");
    }

    #[test]
    fn test_nutrition_mode_all_values() {
        let db = test_db();
        for mode in &["recommended", "targets", "macros"] {
            let mut profile = db.get_profile().unwrap();
            profile.nutrition_mode = mode.to_string();
            db.save_profile(&profile).unwrap();
            let loaded = db.get_profile().unwrap();
            assert_eq!(loaded.nutrition_mode, *mode);
        }
    }

    // ── Activity Entries ──

    #[test]
    fn test_add_and_list_activities() {
        let db = test_db();
        let today = Local::now().date_naive();
        let id1 = db.add_activity(today, "Running", 300, true).unwrap();
        let id2 = db.add_activity(today, "Yoga", 120, false).unwrap();

        let acts = db.daily_activities(today);
        assert_eq!(acts.len(), 2);
        assert_eq!(acts[0].id, id1);
        assert_eq!(acts[0].name, "Running");
        assert_eq!(acts[0].kcal, 300);
        assert!(acts[0].included);
        assert_eq!(acts[1].id, id2);
        assert!(!acts[1].included);
    }

    #[test]
    fn test_daily_included_activity_kcal_sums_only_included() {
        let db = test_db();
        let today = Local::now().date_naive();
        db.add_activity(today, "Run", 300, true).unwrap();
        db.add_activity(today, "Yoga", 120, false).unwrap();
        db.add_activity(today, "Walk", 100, true).unwrap();
        assert_eq!(db.daily_included_activity_kcal(today), 400);
    }

    #[test]
    fn test_set_activity_included_toggles() {
        let db = test_db();
        let today = Local::now().date_naive();
        let id = db.add_activity(today, "Run", 300, true).unwrap();
        db.set_activity_included(id, false).unwrap();
        assert_eq!(db.daily_included_activity_kcal(today), 0);
        db.set_activity_included(id, true).unwrap();
        assert_eq!(db.daily_included_activity_kcal(today), 300);
    }

    #[test]
    fn test_delete_activity_removes_it() {
        let db = test_db();
        let today = Local::now().date_naive();
        let id = db.add_activity(today, "Run", 300, true).unwrap();
        db.delete_activity(id).unwrap();
        assert!(db.daily_activities(today).is_empty());
    }

    // ── App Settings KV Store ──

    #[test]
    fn test_get_setting_returns_none_for_missing_key() {
        let db = test_db();
        assert_eq!(db.get_setting("nonexistent"), None);
    }

    #[test]
    fn test_set_and_get_setting() {
        let db = test_db();
        db.set_setting("theme", "gruvbox").unwrap();
        assert_eq!(db.get_setting("theme"), Some("gruvbox".to_string()));
    }

    #[test]
    fn test_set_setting_overwrites() {
        let db = test_db();
        db.set_setting("key", "v1").unwrap();
        db.set_setting("key", "v2").unwrap();
        assert_eq!(db.get_setting("key"), Some("v2".to_string()));
    }

    #[test]
    fn test_get_setting_bool_defaults_on_missing() {
        let db = test_db();
        assert!(db.get_setting_bool("missing_true", true));
        assert!(!db.get_setting_bool("missing_false", false));
    }

    #[test]
    fn test_set_and_get_setting_bool() {
        let db = test_db();
        db.set_setting_bool("flag", true).unwrap();
        assert!(db.get_setting_bool("flag", false));
        db.set_setting_bool("flag", false).unwrap();
        assert!(!db.get_setting_bool("flag", true));
    }

    #[test]
    fn test_get_setting_bool_ignores_malformed_values() {
        let db = test_db();
        db.set_setting("flag", "maybe").unwrap();
        // Malformed → falls back to default
        assert!(db.get_setting_bool("flag", true));
        assert!(!db.get_setting_bool("flag", false));
    }

    #[test]
    fn test_set_and_get_setting_i64() {
        let db = test_db();
        db.set_setting_i64("count", 42).unwrap();
        assert_eq!(db.get_setting_i64("count", 0), 42);
    }

    #[test]
    fn test_get_setting_i64_defaults_on_missing() {
        let db = test_db();
        assert_eq!(db.get_setting_i64("missing", 99), 99);
    }

    #[test]
    fn test_get_setting_i64_ignores_malformed() {
        let db = test_db();
        db.set_setting("count", "abc").unwrap();
        assert_eq!(db.get_setting_i64("count", 7), 7);
    }

    // ── All Diary Entries (CSV export support) ──

    #[test]
    fn test_all_diary_entries_empty_db() {
        let db = test_db();
        let entries = db.all_diary_entries().unwrap();
        assert!(entries.is_empty());
    }

    #[test]
    fn test_all_diary_entries_returns_all_dates() {
        let db = test_db();
        let food_id = seed_test_food(&db);
        let today = Local::now().date_naive();
        let yesterday = today - chrono::Duration::days(1);
        db.add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        db.add_diary_entry(yesterday, "Breakfast", food_id, 2.0, None, 200.0)
            .unwrap();
        let entries = db.all_diary_entries().unwrap();
        assert_eq!(entries.len(), 2);
        // Chronological: yesterday first
        assert_eq!(entries[0].date, yesterday);
        assert_eq!(entries[1].date, today);
    }

    // ── Custom Water Target ──

    #[test]
    fn test_custom_water_target_stores_and_retrieves() {
        let db = test_db();
        // -2 is the synthetic water metric ID
        assert!(db.get_custom_target(-2).is_none());
        assert!(db.set_custom_target(-2, Some(3000.0), None));
        let (rda, ul) = db.get_custom_target(-2).unwrap();
        assert_eq!(rda, Some(3000.0));
        assert_eq!(ul, None);
    }

    // ── Default Meals Re-seeding ──

    #[test]
    fn test_seed_default_meals_fills_empty_table() {
        let db = test_db();
        let meals = db.get_meals().unwrap();
        // The 4 default meals should be seeded on creation
        assert_eq!(meals.len(), 4);
        assert_eq!(meals[0], "Breakfast");
        assert_eq!(meals[1], "Lunch");
        assert_eq!(meals[2], "Dinner");
        assert_eq!(meals[3], "Snacks");
    }

    #[test]
    fn test_seed_default_meals_noop_when_nonempty() {
        let db = test_db();
        // Meals already seeded. Add a custom one.
        db.conn
            .execute(
                "INSERT INTO meals (name, sort_order) VALUES ('Brunch', 10)",
                [],
            )
            .unwrap();
        // Re-seed (simulates app restart)
        Database::seed_default_meals(&db.conn).unwrap();
        let meals = db.get_meals().unwrap();
        // Custom meal persists — seed didn't wipe it
        assert_eq!(meals.len(), 5);
        assert!(meals.contains(&"Brunch".to_string()));
    }

    #[test]
    fn test_seed_default_meals_recovers_from_empty() {
        let db = test_db();
        // Clear the meals table (simulates corruption)
        db.conn.execute("DELETE FROM meals", []).unwrap();
        assert_eq!(db.get_meals().unwrap().len(), 0);
        // Re-seed
        Database::seed_default_meals(&db.conn).unwrap();
        assert_eq!(db.get_meals().unwrap().len(), 4);
    }

    #[test]
    fn naive_date_arithmetic_is_dst_invariant() {
        use chrono::{Duration, NaiveDate};

        // US Eastern spring-forward 2026-03-08: 02:00 → 03:00 local
        let mar_7 = NaiveDate::from_ymd_opt(2026, 3, 7).unwrap();
        let mar_9 = NaiveDate::from_ymd_opt(2026, 3, 9).unwrap();
        assert_eq!(
            mar_7 + Duration::days(2),
            mar_9,
            "spring-forward must not skew NaiveDate +days",
        );
        assert_eq!(
            mar_9.signed_duration_since(mar_7).num_days(),
            2,
            "spring-forward must not skew NaiveDate diff",
        );

        // US Eastern fall-back 2026-11-01: 02:00 → 01:00 local
        let oct_31 = NaiveDate::from_ymd_opt(2026, 10, 31).unwrap();
        let nov_2 = NaiveDate::from_ymd_opt(2026, 11, 2).unwrap();
        assert_eq!(
            oct_31 + Duration::days(2),
            nov_2,
            "fall-back must not skew NaiveDate +days",
        );
        assert_eq!(
            nov_2.signed_duration_since(oct_31).num_days(),
            2,
            "fall-back must not skew NaiveDate diff",
        );

        // Leap-day boundary: 2028-02-29 → 2028-03-01 is +1 day
        let leap = NaiveDate::from_ymd_opt(2028, 2, 29).unwrap();
        assert_eq!(
            leap + Duration::days(1),
            NaiveDate::from_ymd_opt(2028, 3, 1).unwrap(),
        );
    }

    #[test]
    fn diary_entries_on_dst_days_round_trip_unchanged() {
        // Insert diary rows on the spring-forward, fall-back, and
        // leap-day dates; read them back and confirm the dates land
        // exactly as written (no rounding to a neighbour, no DST
        // gap-induced "no row found").
        let db = test_db();
        for date in &[
            "2026-03-08", // US spring-forward
            "2026-11-01", // US fall-back
            "2028-02-29", // Leap day
        ] {
            db.conn
                .execute(
                    "INSERT INTO diary_entries
                     (date, meal, food_id, gram_weight, created_at, updated_at)
                     VALUES (?1, 'Breakfast', 9, 100,
                             '2026-01-01T00:00:00Z',
                             '2026-01-01T00:00:00Z')",
                    rusqlite::params![date],
                )
                .unwrap();
            let count: i64 = db
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM diary_entries WHERE date = ?1",
                    rusqlite::params![date],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(count, 1, "diary entry on {} must round-trip", date);
        }
    }

    #[test]
    fn two_database_instances_on_same_file_can_each_write_and_see_each_others_writes() {
        let tmp = TempDataDir::new();
        let dir = tmp.path().to_path_buf();
        let a = Database::open(Some(&dir)).unwrap();
        let b = Database::open(Some(&dir)).unwrap();

        a.conn
            .execute(
                "INSERT INTO diary_entries
                 (date, meal, food_id, gram_weight, created_at, updated_at)
                 VALUES ('2026-05-01', 'Breakfast', 9, 100,
                         '2026-05-01T00:00:00Z',
                         '2026-05-01T00:00:00Z')",
                [],
            )
            .unwrap();
        b.conn
            .execute(
                "INSERT INTO diary_entries
                 (date, meal, food_id, gram_weight, created_at, updated_at)
                 VALUES ('2026-05-01', 'Lunch', 9, 200,
                         '2026-05-01T00:00:00Z',
                         '2026-05-01T00:00:00Z')",
                [],
            )
            .unwrap();

        for (label, db) in [("A", &a), ("B", &b)] {
            let count: i64 = db
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM diary_entries WHERE date = '2026-05-01'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(
                count, 2,
                "Database {} should see both rows (own + peer's), got {}",
                label, count,
            );
        }
    }

    #[test]
    fn two_database_instances_can_write_interleaved_from_separate_threads() {
        let tmp = TempDataDir::new();
        let dir = tmp.path().to_path_buf();

        let a = Database::open(Some(&dir)).unwrap();
        let b = Database::open(Some(&dir)).unwrap();

        let h_a = std::thread::spawn(move || {
            for i in 0..20 {
                let meal = format!("A-{}", i);
                a.conn
                    .execute(
                        "INSERT INTO diary_entries
                         (date, meal, food_id, gram_weight, created_at, updated_at)
                         VALUES ('2026-05-02', ?1, 9, 100,
                                 '2026-05-02T00:00:00Z',
                                 '2026-05-02T00:00:00Z')",
                        rusqlite::params![meal],
                    )
                    .expect("A insert");
            }
        });
        let h_b = std::thread::spawn(move || {
            for i in 0..20 {
                let meal = format!("B-{}", i);
                b.conn
                    .execute(
                        "INSERT INTO diary_entries
                         (date, meal, food_id, gram_weight, created_at, updated_at)
                         VALUES ('2026-05-02', ?1, 9, 100,
                                 '2026-05-02T00:00:00Z',
                                 '2026-05-02T00:00:00Z')",
                        rusqlite::params![meal],
                    )
                    .expect("B insert");
            }
        });
        h_a.join().expect("A thread");
        h_b.join().expect("B thread");

        // Open a third Connection just to read — proves the on-disk
        // state is consistent after both writers exit.
        let reader = Database::open(Some(&dir)).unwrap();
        let total: i64 = reader
            .conn
            .query_row(
                "SELECT COUNT(*) FROM diary_entries WHERE date = '2026-05-02'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            total, 40,
            "All 40 interleaved inserts (20 per writer) must land; got {}",
            total,
        );

        let from_a: i64 = reader
            .conn
            .query_row(
                "SELECT COUNT(*) FROM diary_entries
                 WHERE date = '2026-05-02' AND meal LIKE 'A-%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let from_b: i64 = reader
            .conn
            .query_row(
                "SELECT COUNT(*) FROM diary_entries
                 WHERE date = '2026-05-02' AND meal LIKE 'B-%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(from_a, 20, "20 A-* rows");
        assert_eq!(from_b, 20, "20 B-* rows");
    }

    #[test]
    fn wal_writes_survive_a_drop_with_a_lurker_holding_the_wal() {
        // Realistic crash-recovery shape: process A writes lots of
        // rows but dies before SQLite's last-connection-close
        // checkpoint fires (which is what would normally drain
        // the .wal file back into the main DB).
        //
        // We simulate "A died with the .wal still hot" by keeping
        // a second connection (`lurker`) open throughout. SQLite
        // only runs the close-time checkpoint when the LAST
        // connection closes, so A's drop happens with the .wal
        // file still containing uncheckpointed frames. Then the
        // lurker closes, then a fresh Database opens and must
        // recover the WAL.
        let tmp = TempDataDir::new();
        let dir = tmp.path().to_path_buf();

        let lurker = Database::open(Some(&dir)).unwrap();
        // Disable auto-checkpoint on the writer so the frame
        // count never crosses the per-write threshold either.
        let a = Database::open(Some(&dir)).unwrap();
        a.conn
            .execute_batch("PRAGMA wal_autocheckpoint = 0;")
            .unwrap();
        let tx = a.conn.unchecked_transaction().unwrap();
        for i in 0..50 {
            tx.execute(
                "INSERT INTO diary_entries
                 (date, meal, food_id, gram_weight, created_at, updated_at, sort_order)
                 VALUES ('2026-05-15', 'Breakfast', 9, 100,
                         '2026-05-15T00:00:00Z',
                         '2026-05-15T00:00:00Z', ?1)",
                rusqlite::params![i],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        drop(a); // "A crashes" — lurker is still open so no cleanup.

        // Sanity: the .wal file is still hot.
        let wal_path = dir.join("diary.sqlite3-wal");
        assert!(
            wal_path.exists() && std::fs::metadata(&wal_path).unwrap().len() > 0,
            ".wal file missing/empty — the test isn't actually \
             exercising WAL recovery",
        );

        // Now drop the lurker too. SQLite normally checkpoints +
        // truncates here, but the .wal still holds the 50 frames
        // until then.
        drop(lurker);

        // Fresh open — must replay the WAL and surface all 50.
        let b = Database::open(Some(&dir)).unwrap();
        let count: i64 = b
            .conn
            .query_row(
                "SELECT COUNT(*) FROM diary_entries WHERE date = '2026-05-15'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            count, 50,
            "all 50 inserts must survive the WAL drain — recovery failed",
        );
    }

    #[test]
    fn wal_recovery_is_idempotent_across_repeated_opens() {
        // Open → close → open → close → open. Each cycle must
        // see the same row count. A bug where WAL recovery
        // accidentally double-applied frames (e.g. if the
        // checkpoint advance was off-by-one) would surface as
        // duplicate rows on the second open.
        let tmp = TempDataDir::new();
        let dir = tmp.path().to_path_buf();

        {
            let a = Database::open(Some(&dir)).unwrap();
            a.conn
                .execute_batch("PRAGMA wal_autocheckpoint = 0;")
                .unwrap();
            a.conn
                .execute(
                    "INSERT INTO diary_entries
                     (date, meal, food_id, gram_weight, created_at, updated_at)
                     VALUES ('2026-05-16', 'Breakfast', 9, 100,
                             '2026-05-16T00:00:00Z',
                             '2026-05-16T00:00:00Z')",
                    [],
                )
                .unwrap();
        }

        for cycle in 1..=3 {
            let db = Database::open(Some(&dir)).unwrap();
            let count: i64 = db
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM diary_entries WHERE date = '2026-05-16'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(
                count, 1,
                "cycle {} returned {} rows; WAL recovery must be \
                 idempotent (each open should see exactly the rows \
                 that were committed, not double-applied frames)",
                cycle, count,
            );
        }
    }

    #[test]
    fn open_succeeds_even_when_a_stale_zero_byte_wal_file_exists() {
        // Simulates the sequence: process A creates a .wal file
        // (e.g. via OS-level file creation by some utility) but
        // never wrote a valid header. Process B opens the DB.
        // SQLite must NOT confuse the empty file with a valid
        // WAL — it should either truncate it or ignore it.
        // Without this guard, an unrelated tool that touched
        // the .wal would brick the DB on next open.
        let tmp = TempDataDir::new();
        let dir = tmp.path().to_path_buf();

        // Open + close cleanly to create the main DB file.
        let _ = Database::open(Some(&dir)).unwrap();
        let wal_path = dir.join("diary.sqlite3-wal");
        // Drop a zero-byte .wal file alongside the DB.
        std::fs::write(&wal_path, b"").unwrap();
        assert_eq!(std::fs::metadata(&wal_path).unwrap().len(), 0);

        // Should open without panic — and writes should still
        // round-trip (proves the DB is operational, not just
        // openable-then-broken).
        let db = Database::open(Some(&dir)).unwrap();
        db.conn
            .execute(
                "INSERT INTO diary_entries
                 (date, meal, food_id, gram_weight, created_at, updated_at)
                 VALUES ('2026-05-17', 'Breakfast', 9, 100,
                         '2026-05-17T00:00:00Z',
                         '2026-05-17T00:00:00Z')",
                [],
            )
            .expect("write after stale-.wal recovery must succeed");
        let count: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM diary_entries WHERE date = '2026-05-17'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn perf_get_diary_entries_for_day_with_1000_rows_under_500ms() {
        // Seeds 1000 diary entries on one date, queries them once,
        // asserts the read returns under 500 ms. Real-world day
        // counts top out at ~30; 1000 is a stress upper bound that
        // still has to feel snappy.
        let db = test_db();
        seed_test_food(&db);

        let date = chrono::NaiveDate::from_ymd_opt(2026, 5, 14).unwrap();
        // Bulk-insert in a transaction so the seed itself isn't
        // the bottleneck — without a tx, 1000 single-row INSERTs
        // hit fsync 1000 times.
        let tx = db.conn.unchecked_transaction().unwrap();
        for i in 0..1000 {
            tx.execute(
                "INSERT INTO diary_entries
                 (date, meal, food_id, gram_weight, created_at, updated_at, sort_order)
                 VALUES (?1, 'Breakfast', 1, 100, '2026-05-14T00:00:00Z',
                         '2026-05-14T00:00:00Z', ?2)",
                rusqlite::params![date.to_string(), i],
            )
            .unwrap();
        }
        tx.commit().unwrap();

        let start = std::time::Instant::now();
        let rows = db.get_diary_entries(date).unwrap();
        let elapsed = start.elapsed();

        assert_eq!(rows.len(), 1000, "all 1000 rows returned");
        assert!(
            elapsed < std::time::Duration::from_millis(500),
            "get_diary_entries(1000 rows) took {:?} — \
             a 10× regression suggests the food/nutrient subqueries \
             went from O(1) per row to O(N)",
            elapsed,
        );
    }

    #[test]
    fn perf_search_foods_2char_prefix_against_10k_foods_under_200ms() {
        // The shortest queries (< 3 chars per term) skip FTS5 and
        // hit the LIKE-prefix path: `WHERE description LIKE 'ba%'
        // AND deleted_at IS NULL LIMIT 10`. The
        // `idx_foods_description` btree covers this; without it the
        // query would scan all 10 K rows. Budget catches the
        // regression where someone DROPs the index.
        let db = test_db();
        seed_test_food(&db);

        let tx = db.conn.unchecked_transaction().unwrap();
        for i in 100..10_100 {
            tx.execute(
                "INSERT INTO foods (id, description, is_custom, is_recipe)
                 VALUES (?1, ?2, 0, 0)",
                rusqlite::params![i, format!("Banana variety {}", i)],
            )
            .unwrap();
        }
        tx.commit().unwrap();

        let start = std::time::Instant::now();
        let results = db.search_foods("ba", 10);
        let elapsed = start.elapsed();

        assert_eq!(results.len(), 10, "LIMIT 10 honored");
        assert!(
            elapsed < std::time::Duration::from_millis(200),
            "search_foods('ba') against 10 K rows took {:?} — \
             likely the foods.description index isn't being used",
            elapsed,
        );
    }
}
