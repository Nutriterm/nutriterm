//! Native file pickers authorize all paths. The webview can only confirm
//! the current preview, never supply a filename, a command or a download URL.
use anyhow::{bail, ensure, Context, Result};
use chrono::NaiveDate;
use nutriterm::{
    backups,
    barcode_library::Library,
    db::Database,
    food, import,
    import_csv::{
        self,
        persist::{expect_weight_unit, run_import, ImportMode},
        ParsedImport, Warning,
    },
};
use rfd::FileDialog;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use uuid::Uuid;

pub use nutriterm::backups::RESTORED;
mod own;
#[cfg(test)]
mod tests;
const DIARY: &str = "diary.sqlite3";

#[derive(Default)]
pub struct Tools {
    pending: Mutex<Option<(String, Preview)>>,
}

enum Preview {
    Own(Vec<own::Row>, ImportMode, Value),
    Import(Box<ParsedImport>, ImportMode),
    Restore(PathBuf, [u8; 32]),
}

impl Tools {
    fn stage(&self, action: Preview, mut info: Value) -> Result<Value> {
        let id = Uuid::new_v4().to_string();
        info["id"] = json!(id);
        *self
            .pending
            .lock()
            .map_err(|_| anyhow::anyhow!("Reopen the app."))? = Some((id, action));
        Ok(info)
    }

    fn take(&self, id: &Value) -> Result<Preview> {
        let mut guard = self
            .pending
            .lock()
            .map_err(|_| anyhow::anyhow!("Reopen the app."))?;
        let message = "Please preview again.";
        ensure!(
            guard.as_ref().is_some_and(|(s, _)| id.as_str() == Some(s)),
            message
        );
        Ok(guard.take().context(message)?.1)
    }

    pub fn request(&self, dir: &PathBuf, method: &str, args: Value) -> Result<Value> {
        match method {
            "toolsCancel" => {
                self.take(&args[0])?;
                Ok(Value::Null)
            }
            "toolsExport" => {
                let format = args[0].as_str().context("Choose an export format.")?;
                ensure!(matches!(format, "csv" | "json"), "Use CSV or JSON.");
                let from = date(&args[1])?;
                let to = date(&args[2])?;
                ensure!(from <= to, "Check the start and end dates.");
                let Some(path) = FileDialog::new()
                    .set_title("Save diary entries to a new file")
                    .set_file_name(format!("Nutriterm-{from}-{to}.{format}"))
                    .add_filter(format.to_uppercase(), &[format])
                    .save_file()
                else {
                    return Ok(Value::Null);
                };
                let count = export(&Database::open(Some(dir))?, &path, format, from, to)?;
                Ok(json!({"count":count, "path":path.display().to_string()}))
            }
            "toolsImport" => {
                let mode = match args[1].as_str() {
                    Some("skip") => ImportMode::Skip,
                    Some("append") => ImportMode::Append,
                    _ => bail!("Choose an import mode."),
                };
                if args[0] == "nutriterm" {
                    let Some(path) = FileDialog::new()
                        .set_title("Choose a Nutriterm food-entry export")
                        .add_filter("Nutriterm exports", &["json", "csv"])
                        .pick_file()
                    else {
                        return Ok(Value::Null);
                    };
                    let rows = own::parse(&path)?;
                    let db = Database::open(Some(dir))?;
                    let info = own::apply(&db, &rows, mode, None)?;
                    return self.stage(Preview::Own(rows, mode, info.clone()), info);
                }
                let Some(path) = FileDialog::new()
                    .set_title("Choose a folder of unzipped CSV exports")
                    .pick_folder()
                else {
                    return Ok(Value::Null);
                };
                let mut parsed = parse_folder(&path, &args[0])?;
                let mut db = Database::open(Some(dir))?;
                expect_weight_unit(&db, &mut parsed)?;
                let info = apply_import(&mut db, &parsed, mode, true)?;
                self.stage(Preview::Import(Box::new(parsed), mode), info)
            }
            "toolsWeightUnit" => {
                let Preview::Import(mut parsed, mode) = self.take(&args[0])? else {
                    bail!("Please preview again.");
                };
                parsed.read_weights(args[1] == "kg");
                let info = apply_import(&mut Database::open(Some(dir))?, &parsed, mode, true)?;
                self.stage(Preview::Import(parsed, mode), info)
            }
            "toolsRestore" => {
                // The page can only name the day of an automatic backup.
                let path = if args[0].is_null() {
                    FileDialog::new()
                        .set_title("Choose an original Nutriterm backup folder")
                        .pick_folder()
                } else {
                    Some(backups::folder(dir, date(&args[0])?))
                };
                let Some(path) = path else {
                    return Ok(Value::Null);
                };
                ensure!(
                    path.canonicalize()? != dir.canonicalize()?,
                    "That’s your current diary. Choose a backup folder to restore."
                );
                let (action, info) = inspect(&path)?;
                self.stage(action, info)
            }
            "toolsConfirm" => match self.take(&args[0])? {
                Preview::Own(rows, mode, expected) => {
                    own::apply(&Database::open(Some(dir))?, &rows, mode, Some(&expected))
                }
                Preview::Import(parsed, mode) => {
                    apply_import(&mut Database::open(Some(dir))?, &parsed, mode, false)
                }
                Preview::Restore(path, digest) => {
                    let Some(dest) = FileDialog::new()
                        .set_title("Choose where to create a new restored diary")
                        .pick_folder()
                    else {
                        return Ok(Value::Null);
                    };
                    let copy = restore(&path, digest, &dest)?;
                    launch(copy, dir)
                }
            },
            "toolsOpenCopy" => {
                let Some(path) = FileDialog::new()
                    .set_title("Open a previously restored Nutriterm folder")
                    .pick_folder()
                else {
                    return Ok(Value::Null);
                };
                launch(path, dir)
            }
            "toolsSources" => sources(&Database::open(Some(dir))?),
            "toolsCatalog" => {
                let source = args[0].as_str().context("Choose a catalog.")?;
                let db = Database::open(Some(dir))?;
                match source {
                    "branded" => import::branded::download_and_import(db.conn())?,
                    "dsld" => {
                        import::dsld::download_and_import(db.conn())?;
                    }
                    "sr-legacy" => import::sr_legacy::download_and_import(db.conn())?,
                    "fndds" => import::fndds::download_and_import(db.conn())?,
                    "off-library" => {
                        let library = Library::beside(&db, true).context("No diary folder")?;
                        library.download(|_| {})?;
                    }
                    "supplements" => import::supplements::import_builtin(db.conn())?,
                    "off" | "branded-zip" | "sr-zip" | "fndds-zip" | "dsld-file" => {
                        let Some(file) = FileDialog::new()
                            .set_title("Choose a catalog file")
                            .pick_file()
                        else {
                            return Ok(Value::Null);
                        };
                        local_catalog(&db, source, &file)?;
                    }
                    _ => bail!("Unknown catalog."),
                }
                sources(&db)
            }
            _ => bail!("Unknown data tool."),
        }
    }
}

fn sources(db: &Database) -> Result<Value> {
    Ok(json!(db
        .list_sources()?
        .into_iter()
        .chain(Library::listed(db))
        .map(|(_, name, count)| json!({"name":name,"count":count}))
        .collect::<Vec<_>>()))
}

fn local_catalog(db: &Database, kind: &str, path: &Path) -> Result<()> {
    ensure!(path.symlink_metadata()?.is_file(), "Select a regular file.");
    match kind {
        "off" => {
            let mut tsv = csv::ReaderBuilder::new().delimiter(b'\t').from_path(path)?;
            ensure!(
                tsv.headers()?.iter().any(|s| s == "product_name"),
                "Choose an uncompressed Open Food Facts TSV file."
            );
            import::off::import_from_file(db.conn(), path)?;
        }
        "branded-zip" => import::branded::import_from_zip(db.conn(), File::open(path)?)?,
        "sr-zip" => import::sr_legacy::import_from_zip(db.conn(), File::open(path)?)?,
        "fndds-zip" => import::fndds::import_from_zip(db.conn(), File::open(path)?)?,
        "dsld-file" => {
            import::dsld::import_from_file(db.conn(), path)?;
        }
        _ => bail!("Unknown file type."),
    }
    Ok(())
}

fn parse_folder(path: &Path, source: &Value) -> Result<ParsedImport> {
    let files = import_csv::read_folder(path)?;
    let source = if source == "auto" {
        import_csv::detect_export(&files)
            .context("Couldn’t identify the export. Choose its source first.")?
    } else {
        serde_json::from_value(source.clone())?
    };
    Ok(import_csv::parse_import(source, files))
}

const WARNING_LINES: usize = 20;

/// One biometrics file can skip thousands of rows for the same reason. Say it
/// once per file with a count, so Import now stays within reach. Returns the
/// lines to show and how many more there were. The terminal lists every row.
fn summarize(warnings: &[Warning]) -> (Vec<String>, usize) {
    let mut groups: Vec<(&Warning, usize)> = Vec::new();
    let mut seen = HashMap::new();
    for warning in warnings {
        let index = *seen
            .entry((&warning.file, &warning.message))
            .or_insert(groups.len());
        if index == groups.len() {
            groups.push((warning, 0));
        }
        groups[index].1 += 1;
    }
    // Header warnings concern the whole file. Don't let rows crowd them out.
    groups.sort_by_key(|(warning, _)| warning.row > 1);
    let lines = groups
        .iter()
        .take(WARNING_LINES)
        .map(|(warning, count)| {
            let place = match count {
                1 => format!("line {}", warning.row),
                _ => format!("{count} rows from line {}", warning.row),
            };
            let (file, message) = (clip(&warning.file, 60), clip(&warning.message, 200));
            format!("{file} · {place} · {message}")
        })
        .collect();
    (lines, groups.len().saturating_sub(WARNING_LINES))
}

/// Exported text can be any length and contain line breaks.
fn clip(text: &str, length: usize) -> String {
    let mut line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((end, _)) = line.char_indices().nth(length) {
        line.truncate(end);
        line.push('…');
    }
    line
}

fn apply_import(
    db: &mut Database,
    parsed: &ParsedImport,
    mode: ImportMode,
    preview: bool,
) -> Result<Value> {
    ensure!(
        !parsed.files_processed.is_empty() || !parsed.errors.is_empty(),
        "No supported CSVs found. Choose another folder with unzipped CSV files."
    );
    let result = run_import(db, parsed.source, mode, parsed, preview)?;
    let (messages, more) = summarize(&parsed.warnings);
    Ok(
        json!({"source":parsed.source, "mode":if mode==ImportMode::Skip {"skip"} else {"append"},
        "counts":result.counts, "different":result.differing_skipped, "weights":parsed.weights_read(),
        "skipped":parsed.files_skipped.len(),
        "files":parsed.files_skipped.iter().take(30).map(|s| clip(&s.file, 60)).collect::<Vec<_>>(),
        "warnings":parsed.warnings.len(),
        "unknown":parsed.unknown_headers.len(), "legacy":result.legacy.len(),
        "ignored":parsed.unknown_headers.iter().flat_map(|u| &u.headers).take(12).map(|h| h.chars().take(48).collect::<String>()).collect::<Vec<_>>(),
        "messages":messages, "more":more}),
    )
}

fn date(value: &Value) -> Result<NaiveDate> {
    Ok(value.as_str().context("Select a date.")?.parse()?)
}

fn export(
    db: &Database,
    path: &Path,
    format: &str,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<usize> {
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(format)),
        "Keep the selected file extension."
    );
    ensure!(
        !path.try_exists()?,
        "Choose a new filename. Existing files are preserved."
    );
    let parent = path.parent().context("Choose a folder.")?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    let entries = db
        .all_diary_entries()?
        .into_iter()
        .filter(|e| (from..=to).contains(&e.date))
        .collect::<Vec<_>>();
    ensure!(!entries.is_empty(), "No foods logged in that date range.");
    match format {
        "csv" => {
            let mut writer = csv::Writer::from_writer(temp.as_file_mut());
            writer.write_record([
                "date", "meal", "food", "grams", "calories", "protein", "carbs", "fat",
            ])?;
            for e in &entries {
                writer.write_record([
                    e.date.to_string(),
                    food::csv_text(&e.meal).into(),
                    food::csv_text(&e.food_name).into(),
                    e.grams().map(|g| g.to_string()).unwrap_or_default(),
                    food::csv_value(e.calories, 1),
                    food::csv_value(e.protein, 1),
                    food::csv_value(e.carbs, 1),
                    food::csv_value(e.fat, 1),
                ])?;
            }
            writer.flush()?;
        }
        "json" => {
            let rows = entries
                .iter()
                .map(|e| {
                    json!({
                        "date":e.date, "id":e.id, "meal":e.meal, "food_id":e.food_id,
                        "food":e.food_name, "grams":e.grams(), "calories":e.calories,
                        "protein":e.protein, "carbs":e.carbs, "fat":e.fat
                    })
                })
                .collect::<Vec<_>>();
            serde_json::to_writer(
                temp.as_file_mut(),
                &json!({"schema_version":1,"from":from,"to":to,"entries":rows}),
            )?;
        }
        _ => bail!("Unsupported format."),
    }
    temp.as_file_mut().flush()?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path)
        .context("Couldn’t save the export. Choose a new filename.")?;
    Ok(entries.len())
}

fn inspect(folder: &Path) -> Result<(Preview, Value)> {
    let copy = backups::inspect(folder)?;
    let info = json!({
        "count": copy.entries, "from": copy.from, "to": copy.to,
        "activities": copy.activities, "upgrade": copy.upgrade,
    });
    Ok((Preview::Restore(copy.file, copy.digest), info))
}

// A checked copy in a new folder. The original backup stays as it is.
fn restore(source: &Path, expected: [u8; 32], parent: &Path) -> Result<PathBuf> {
    Ok(backups::restore(source, expected, parent)?.keep())
}

fn launch(folder: PathBuf, current: &Path) -> Result<Value> {
    ensure!(
        current.canonicalize()? != folder.canonicalize()?,
        "That diary is already open here."
    );
    ensure!(
        folder
            .join(RESTORED)
            .symlink_metadata()
            .is_ok_and(|m| m.is_file())
            && folder
                .join(DIARY)
                .symlink_metadata()
                .is_ok_and(|m| m.is_file()),
        "Select a restored Nutriterm folder."
    );
    std::process::Command::new(std::env::current_exe()?)
        .arg("--data-dir")
        .arg(&folder)
        .spawn()
        .with_context(|| format!("Use Open restored to open the copy in {}", folder.display()))?;
    Ok(json!({"folder":folder.display().to_string()}))
}
