//! Optional offline library of packaged foods for the terminal, the desktop
//! shell and the web host, found by barcode or by name. Separate from the diary
//! and its connections. Only an explicit, permitted download contacts the fixed
//! source. No barcode or search reaches that request.
use crate::food_facts::{Product, Unit};
use crate::nutrition::{
    CARBOHYDRATE, ENERGY_KCAL, FIBER, PROTEIN, SATURATED_FAT, SODIUM, SUGAR, TOTAL_FAT,
};
use crate::packaged::{self, Packaged};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::{params, Connection, OpenFlags, Row};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::Duration,
};
use ureq::{http::Uri, Agent};

mod names;

const URL: &str = "https://github.com/TerjeRu/lethio-food-db/releases/download/off-derived-build19/lethio-off-derived-build19.sqlite";
const NAME: &str = "off-19.sqlite";
pub const SIZE: u64 = 111_624_192;
pub const PRODUCTS: i64 = 520_432;
const DIGEST: &str = "8ea8ac611a0d3eb8788ee22b062cd9ca8fcf6397051eed1b490dc7559808f7f5";

pub struct Library {
    directory: PathBuf,
    allow_downloads: bool,
    state: Arc<Mutex<State>>,
}

enum State {
    Unchecked,
    Missing,
    Ready(Shelf),
    Downloading(Arc<Transfer>),
    Failed,
}

/// A verified library, with its names once they are attached.
struct Shelf {
    db: Connection,
    names: Names,
}

#[derive(Clone, Copy, PartialEq)]
enum Names {
    Unchecked,
    /// Being made. A second try follows an index that couldn't be read.
    Building {
        again: bool,
    },
    Ready {
        again: bool,
    },
    Failed,
}

/// What a search by name found.
#[derive(Default)]
pub struct Found {
    /// The names are still being indexed. Ask again shortly.
    pub preparing: bool,
    /// There were more matches than these.
    pub limited: bool,
    pub foods: Vec<Packaged>,
}

impl Library {
    pub fn new(dir: &Path, allow_downloads: bool) -> Self {
        Self {
            directory: dir.join("barcode-library"),
            allow_downloads,
            state: Arc::new(Mutex::new(State::Unchecked)),
        }
    }

    /// The library in the diary's folder. A diary in memory has none.
    pub fn beside(db: &crate::db::Database, allow_downloads: bool) -> Option<Self> {
        let diary = db.conn().path().filter(|path| !path.is_empty())?;
        Some(Self::new(Path::new(diary).parent()?, allow_downloads))
    }

    pub fn call(&self, method: &str, args: &Value) -> Result<Value> {
        let args = args.as_array().context("Expected barcode arguments.")?;
        let lookup = match (method, args.as_slice()) {
            ("barcodeStatus" | "barcodeCancel" | "barcodeDownload", []) => None,
            ("barcodeLookup", [Value::String(code)])
                if code.len() == 14 && crate::normalize_barcode(code).as_ref() == Some(code) =>
            {
                Some(code.as_str())
            }
            _ => bail!("Invalid barcode request."),
        };
        if let Some(code) = lookup {
            return Ok(self.find(code)?.map_or(Value::Null, |item| {
                let Product {
                    name,
                    brand,
                    nutrients,
                    ..
                } = item.food;
                json!({"name":name, "brand":brand, "nutrients":nutrients})
            }));
        }
        let mut state = self.checked()?;
        match (method, &*state) {
            ("barcodeDownload", State::Missing | State::Failed) if self.allow_downloads => {
                let transfer = Arc::new(Transfer::new());
                *state = State::Downloading(transfer.clone());
                let directory = self.directory.clone();
                let result = self.state.clone();
                if std::thread::Builder::new()
                    .name("barcode-download".into())
                    .spawn(move || transfer.run(directory, result))
                    .is_err()
                {
                    *state = State::Failed;
                }
            }
            ("barcodeCancel", State::Downloading(transfer)) => transfer.cancel(),
            _ => (),
        }
        Ok(match &*state {
            State::Ready(_) => json!({"state":"ready","bytes":SIZE}),
            State::Downloading(t) => json!({
                "state":"downloading", "bytes":t.bytes.load(Ordering::Relaxed),
                "cancelling":t.cancelled.load(Ordering::Relaxed)
            }),
            _ if !self.allow_downloads => json!({"state":"disabled","bytes":0}),
            State::Failed => json!({"state":"error","bytes":0}),
            _ => json!({"state":"missing","bytes":0}),
        })
    }

    /// Every caller waits on a worker of its own. Verify lazily once per
    /// process and keep that read-only connection, even on offline hosts.
    fn checked(&self) -> Result<MutexGuard<'_, State>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Reopen Nutriterm."))?;
        // Another program may have downloaded it since.
        let new = matches!(*state, State::Missing) && self.directory.join(NAME).exists();
        if new || matches!(*state, State::Unchecked) {
            *state = restore(&self.directory).unwrap_or(State::Failed);
        }
        Ok(state)
    }

    /// The label for 14 checked digits.
    pub fn find(&self, code: &str) -> Result<Option<Packaged>> {
        match &*self.checked()? {
            State::Ready(shelf) => {
                find(&shelf.db, code).map_err(|_| anyhow::anyhow!("Couldn’t read extra barcodes."))
            }
            _ => Ok(None),
        }
    }

    /// The labels for typed digits, which can be two different barcodes.
    pub fn find_typed(&self, typed: &str) -> Result<Vec<Packaged>> {
        let mut foods = Vec::new();
        for code in crate::barcode_readings(typed) {
            foods.extend(self.find(&code)?);
        }
        Ok(foods)
    }

    /// Products whose name or brand has these words, the closest first. Empty
    /// without the library.
    pub fn search(&self, typed: &str, region: Option<&str>) -> Result<Found> {
        let mut state = self.checked()?;
        let State::Ready(shelf) = &mut *state else {
            return Ok(Found::default());
        };
        if shelf.names == Names::Unchecked {
            shelf.names = if names::current(&self.directory)
                && names::attach(&shelf.db, &self.directory).is_ok()
            {
                Names::Ready { again: false }
            } else {
                self.index(false)
            };
        }
        if let Names::Ready { again } = shelf.names {
            match names::search(&shelf.db, typed) {
                Ok((foods, limited)) => {
                    return Ok(Found {
                        limited,
                        foods: packaged::rank(typed, region, foods),
                        ..Found::default()
                    })
                }
                Err(_) => {
                    names::detach(&shelf.db);
                    // One index that can't be read is made again.
                    shelf.names = if again {
                        Names::Failed
                    } else {
                        self.index(true)
                    };
                }
            }
        }
        Ok(Found {
            preparing: matches!(shelf.names, Names::Building { .. }),
            ..Found::default()
        })
    }

    /// Index the names on a thread. Barcodes can be looked up meanwhile.
    fn index(&self, again: bool) -> Names {
        let (directory, state) = (self.directory.clone(), self.state.clone());
        let work = move || {
            let made = names::build(&directory, again);
            let Ok(mut state) = state.lock() else { return };
            if let State::Ready(shelf) = &mut *state {
                let made = made.and_then(|()| names::attach(&shelf.db, &directory));
                shelf.names = match made {
                    Ok(()) => Names::Ready { again },
                    Err(_) => Names::Failed,
                };
            }
        };
        match std::thread::Builder::new()
            .name("food-names".into())
            .spawn(work)
        {
            Ok(_) => Names::Building { again },
            Err(_) => Names::Failed,
        }
    }

    /// The page's search. `held` tells which of these barcodes the diary has
    /// foods for, which its own search lists.
    pub fn search_beside(
        &self,
        args: &Value,
        held: impl FnOnce(&str, Value) -> Result<Value>,
    ) -> Result<Value> {
        let (typed, region) = match args.as_array().map(Vec::as_slice) {
            Some([Value::String(typed), Value::String(locale)]) if typed.len() <= 1024 => {
                (typed, packaged::region(locale))
            }
            _ => bail!("Invalid search."),
        };
        let mut found = self
            .search(typed, region.as_deref())
            .map_err(|_| anyhow::anyhow!("Couldn’t search packaged foods."))?;
        if !found.foods.is_empty() {
            let codes: Vec<&str> = found.foods.iter().map(|item| item.gtin.as_str()).collect();
            let held = held("heldBarcodes", json!([codes]))?;
            let held = held.as_array().context("Expected barcodes")?;
            found
                .foods
                .retain(|item| !held.iter().any(|code| *code == item.gtin));
        }
        let foods: Vec<Value> = found.foods.iter().map(Packaged::hit).collect();
        Ok(json!({"preparing":found.preparing, "limited":found.limited, "foods":foods}))
    }

    /// Download the library here and now, with what has arrived so far.
    pub fn download(&self, mut progress: impl FnMut(u64)) -> Result<()> {
        ensure!(self.allow_downloads);
        if matches!(*self.checked()?, State::Ready(_)) {
            return Ok(());
        }
        let transfer = Arc::new(Transfer::new());
        let (worker, directory, state) =
            (transfer.clone(), self.directory.clone(), self.state.clone());
        let work = std::thread::spawn(move || worker.install(&directory, &state));
        while !work.is_finished() {
            progress(transfer.bytes.load(Ordering::Relaxed));
            std::thread::sleep(Duration::from_millis(100));
        }
        work.join()
            .map_err(|_| anyhow::anyhow!("The download stopped."))??;
        // Index the names now, so the first search doesn't wait.
        self.search_now("", None).map(drop)
    }

    pub fn installed(&self) -> Result<bool> {
        Ok(matches!(*self.checked()?, State::Ready(_)))
    }

    /// Its row among the installed catalogs: code, name and products.
    pub fn listed(db: &crate::db::Database) -> Option<(String, String, i64)> {
        let installed = Self::beside(db, false)?.installed().unwrap_or(false);
        let name = "Open Food Facts packaged foods";
        installed.then(|| ("off-library".into(), name.into(), PRODUCTS))
    }

    /// Search again until the names are ready. Not for a UI thread.
    pub fn search_now(&self, typed: &str, region: Option<&str>) -> Result<Found> {
        loop {
            let found = self.search(typed, region)?;
            if !found.preparing {
                return Ok(found);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

struct Transfer {
    agent: Agent,
    bytes: AtomicU64,
    cancelled: AtomicBool,
}

impl Transfer {
    fn new() -> Self {
        let setup = Some(Duration::from_secs(20));
        let agent = Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_resolve(setup)
            .timeout_connect(setup)
            .timeout_send_request(setup)
            .timeout_recv_response(setup)
            .timeout_per_read(Some(Duration::from_secs(30)))
            .timeout_global(Some(Duration::from_secs(3600)))
            .build()
            .into();
        Self {
            agent,
            bytes: AtomicU64::new(0),
            cancelled: AtomicBool::new(false),
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.agent.clone().shutdown();
    }

    fn fetch(&self) -> Result<impl Read> {
        let get = |url: &str| {
            self.agent
                .get(url)
                .header("Accept-Encoding", "identity")
                .call()
        };
        let mut response = get(URL)?;
        if response.status().is_redirection() {
            let url = response
                .headers()
                .get("location")
                .context("No asset URL")?
                .to_str()?;
            ensure!(release_host(url), "Unexpected asset host");
            response = get(url)?;
        }
        ensure!(response.status() == 200, "No barcode download");
        if let Some(length) = response.headers().get("content-length") {
            ensure!(
                length.to_str()?.parse::<u64>()? == SIZE,
                "Unexpected length"
            );
        }
        Ok(response.into_body().into_reader())
    }

    fn run(&self, directory: PathBuf, result: Arc<Mutex<State>>) {
        if self.install(&directory, &result).is_err() {
            if let Ok(mut state) = result.lock() {
                *state = if self.cancelled.load(Ordering::Relaxed) {
                    State::Missing
                } else {
                    State::Failed
                };
            }
        }
    }

    fn install(&self, directory: &Path, result: &Mutex<State>) -> Result<()> {
        let mut folder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            folder.mode(0o700);
        }
        folder.recursive(true).create(directory)?;
        // Coordinate with any other process working in this directory.
        // No diary or sync locks are held while fetching the library.
        let guard = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("download.lock"))?;
        guard.try_lock()?;
        let path = directory.join(NAME);
        match restore(directory)? {
            ready @ State::Ready(_) => {
                *result
                    .lock()
                    .map_err(|_| anyhow::anyhow!("Reopen Nutriterm."))? = ready;
                return Ok(());
            }
            // Recover the space only after verifying this copy is damaged.
            State::Failed => fs::remove_file(&path)?,
            _ => (),
        }
        let part = directory.join("off-19.part");
        if part.try_exists()? {
            fs::remove_file(&part)?;
        }
        let pending;
        {
            let file = File::create_new(&part)?;
            pending = Partial(part);
            ensure!(!self.cancelled.load(Ordering::Relaxed));
            self.copy(self.fetch()?, &file, SIZE, DIGEST)?;
            file.sync_all()?;
        }

        // Cancellation and publication take the same mutex. A cancelled
        // worker can never publish or overwrite a later download.
        let mut state = result
            .lock()
            .map_err(|_| anyhow::anyhow!("Reopen Nutriterm."))?;
        ensure!(!self.cancelled.load(Ordering::Relaxed));
        fs::rename(&pending.0, &path)?;
        *state = shelve(&path)?;
        Ok(())
    }

    fn copy(
        &self,
        input: impl Read,
        mut output: impl Write,
        size: u64,
        digest: &str,
    ) -> Result<()> {
        let mut hash = Sha256::new();
        let mut input = input.take(size + 1);
        let mut buf = vec![0; 128 * 1024];
        let mut count = 0;
        loop {
            ensure!(!self.cancelled.load(Ordering::Relaxed));
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            count += n as u64;
            ensure!(count <= size);
            output.write_all(&buf[..n])?;
            hash.update(&buf[..n]);
            self.bytes.store(count, Ordering::Relaxed);
        }
        ensure!(count == size && format!("{:x}", hash.finalize()) == digest);
        Ok(())
    }
}

struct Partial(PathBuf);
impl Drop for Partial {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn release_host(url: &str) -> bool {
    url.parse::<Uri>().is_ok_and(|uri| {
        uri.scheme_str() == Some("https")
            && matches!(
                uri.authority().map(|a| a.as_str()),
                Some(
                    "release-assets.githubusercontent.com"
                        | "release-assets.githubusercontent.com:443"
                )
            )
    })
}

fn restore(dir: &Path) -> Result<State> {
    let path = dir.join(NAME);
    let mut file = match File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(State::Missing),
        Err(e) => return Err(e.into()),
    };
    if file.metadata()?.len() != SIZE {
        return Ok(State::Failed);
    }
    if names::current(dir) {
        return shelve(&path);
    }
    let mut hash = Sha256::new();
    let mut buf = vec![0; 128 * 1024];
    let mut count = 0;
    loop {
        let n = file.read(&mut buf)?;
        count += n as u64;
        if n == 0 || count > SIZE {
            break;
        }
        hash.update(&buf[..n]);
    }
    if count != SIZE || format!("{:x}", hash.finalize()) != DIGEST {
        return Ok(State::Failed);
    }
    shelve(&path)
}

fn shelve(path: &Path) -> Result<State> {
    Ok(State::Ready(Shelf {
        db: open(path)?,
        names: Names::Unchecked,
    }))
}

fn open(path: &Path) -> Result<Connection> {
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}

fn find(db: &Connection, code: &str) -> Result<Option<Packaged>> {
    // GTINs in the release file retain their original EAN/UPC widths.
    let keys = [14, 13, 12, 8].map(|width| {
        let (prefix, key) = code.split_at(14 - width);
        prefix.bytes().all(|b| b == b'0').then_some(key)
    });
    let mut query = db.prepare_cached(
        "SELECT b.barcode,f.name,f.brand,f.kcal_100g,f.protein_100g,f.fat_100g,
                f.carbs_100g,f.fiber_100g,f.sugar_100g,f.sat_fat_100g,f.sodium_100g,f.nutrition_basis
         FROM food_barcodes b JOIN foods f ON f.id=b.food_id
         WHERE b.barcode IN (?1,?2,?3,?4) ORDER BY length(b.barcode) DESC,f.id",
    )?;
    let mut rows = query.query(params![keys[0], keys[1], keys[2], keys[3]])?;
    // A longer spelling or older record may not have gram-based values.
    // Prefer its spelling only if the label can actually be reviewed.
    while let Some(row) = rows.next()? {
        if let Some(food) = label(row) {
            let gtin = code.to_owned();
            return Ok(Some(Packaged {
                gtin,
                food,
                country: None,
            }));
        }
    }
    Ok(None)
}

// Reject malformed labels individually. A missing optional nutrient stays
// unknown. Diary foods have sodium in mg and other macros in g.
fn label(row: &Row<'_>) -> Option<Product> {
    row.get::<_, String>(0).ok()?;
    let name = row.get::<_, String>(1).ok()?;
    let brand = row.get::<_, Option<String>>(2).ok()?.unwrap_or_default();
    if name.trim().is_empty()
        || name.len() > 4096
        || brand.len() > 4096
        || row.get::<_, String>(11).ok()? != "g"
    {
        return None;
    }
    let mut nutrients = BTreeMap::new();
    for (i, id) in [
        ENERGY_KCAL,
        PROTEIN,
        TOTAL_FAT,
        CARBOHYDRATE,
        FIBER,
        SUGAR,
        SATURATED_FAT,
        SODIUM,
    ]
    .into_iter()
    .enumerate()
    {
        let value = row.get::<_, Option<f64>>(i + 3).ok()?;
        if let Some(value) = value {
            if !(0.0..=if i == 0 { 900.0 } else { 100.0 }).contains(&value) {
                return None;
            }
            nutrients.insert(id, if id == SODIUM { value * 1000.0 } else { value });
        } else if i < 4 {
            return None;
        }
    }
    let short = |text: String, most: usize| text.chars().take(most).collect::<String>();
    Some(Product {
        // Any of these can be saved with the diary.
        name: short(name, crate::db::MAX_FOOD_CHARS),
        brand: short(brand, crate::db::MAX_BRAND_CHARS),
        nutrients,
        per: Unit::G,
        serving: None,
    })
}

#[cfg(test)]
impl Library {
    /// A few products in a diary's folder, without the release's checksum.
    pub(crate) fn sample(dir: &Path) -> Result<Self> {
        let library = Self::new(dir, false);
        names::tests::library(&library.directory)?;
        let db = open(&library.directory.join(NAME))?;
        let names = Names::Unchecked;
        *library.state.lock().unwrap() = State::Ready(Shelf { db, names });
        Ok(library)
    }
}

#[cfg(test)]
impl State {
    fn shelf(&mut self) -> &mut Shelf {
        match self {
            State::Ready(shelf) => shelf,
            _ => panic!("no library"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_writer_keeps_its_partial_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let library = Library::new(dir.path(), true);
        fs::create_dir(&library.directory)?;
        let lock = File::create_new(library.directory.join("download.lock"))?;
        lock.try_lock()?;
        let partial = library.directory.join("off-19.part");
        fs::write(&partial, b"working")?;
        let transfer = Transfer::new();
        transfer.cancel();
        assert!(transfer
            .install(&library.directory, &library.state)
            .is_err());
        assert_eq!(fs::read(partial)?, b"working");
        Ok(())
    }

    #[test]
    fn disabled_host_keeps_local_lookup_and_rejects_arbitrary_arguments() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let library = Library::new(dir.path(), false);
        for method in ["barcodeStatus", "barcodeDownload", "barcodeCancel"] {
            assert_eq!(
                library.call(method, &json!([]))?,
                json!({"state":"disabled","bytes":0})
            );
            assert!(library.call(method, &json!(["extra"])).is_err());
        }
        for args in [
            json!([]),
            json!(["036000291452"]),
            json!(["00036000291453"]),
            json!([0]),
        ] {
            assert!(library.call("barcodeLookup", &args).is_err());
        }
        assert_eq!(
            library.call("barcodeLookup", &json!(["00036000291452"]))?,
            Value::Null
        );
        assert!(!library.directory.exists());
        let names = Names::Unchecked;
        *library.state.lock().unwrap() = State::Ready(Shelf {
            db: fixture()?,
            names,
        });
        assert_eq!(library.call("barcodeStatus", &json!([]))?["state"], "ready");
        assert_eq!(
            library.call("barcodeLookup", &json!(["00000096385074"]))?["name"],
            "Sample"
        );
        Ok(())
    }

    fn fixture() -> Result<Connection> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(
            "CREATE TABLE food_barcodes(barcode,food_id);
             CREATE TABLE foods(id,name,brand,kcal_100g,protein_100g,fat_100g,carbs_100g,
                 fiber_100g,sugar_100g,sat_fat_100g,sodium_100g,nutrition_basis);
             INSERT INTO food_barcodes VALUES ('96385074',1),('036000291452',1),('4006381333931',1),('10012345000017',1),('01234558',2);
             INSERT INTO foods VALUES (1,'Sample',NULL,340,11,8,56,6,NULL,0,0.248,'g'),
                 (2,'Bad label','Brand',250,2,20,10,NULL,'missing',NULL,NULL,'g');",
        )?;
        Ok(db)
    }

    #[test]
    fn indexed_labels_use_gtin_widths_usda_units_and_optional_values() -> Result<()> {
        let db = fixture()?;
        for code in [
            "00000096385074",
            "00036000291452",
            "04006381333931",
            "10012345000017",
        ] {
            let found = find(&db, code)?.context("Expected a label")?;
            assert_eq!(found.gtin, code);
            assert_eq!(
                serde_json::to_value(&found.food)?,
                json!({
                    "name":"Sample","brand":"","per":"g","serving":null,
                    "nutrients":{"1008":340.0,"1003":11.0,"1004":8.0,"1005":56.0,"1079":6.0,"1258":0.0,"1093":248.0}
                })
            );
        }
        // Never strip a significant leading digit or coerce malformed cells.
        assert!(find(&db, "11000096385074")?.is_none());
        assert!(find(&db, "00000001234558")?.is_none());
        db.execute("UPDATE foods SET sugar_100g=250 WHERE id=2", [])?;
        assert!(find(&db, "00000001234558")?.is_none());
        db.execute(
            "UPDATE foods SET sugar_100g=2,nutrition_basis='ml' WHERE id=2",
            [],
        )?;
        assert!(find(&db, "00000001234558")?.is_none());
        assert_eq!(find(&db, "00000096385074")?.unwrap().food.name, "Sample");
        Ok(())
    }

    #[test]
    fn skips_unusable_longer_and_duplicate_labels() -> Result<()> {
        let db = fixture()?;
        db.execute_batch(
            "INSERT INTO foods VALUES (0,'Liquid',NULL,99,1,2,3,NULL,NULL,NULL,NULL,'ml');
             INSERT INTO food_barcodes VALUES ('00036000291452',0),('036000291452',0);",
        )?;
        assert_eq!(find(&db, "00036000291452")?.unwrap().food.name, "Sample");
        Ok(())
    }

    #[test]
    fn fixed_download_is_bounded_and_cancellable() -> Result<()> {
        assert!(release_host(
            "https://release-assets.githubusercontent.com/example?test=123"
        ));
        assert!(!release_host("https://example.org/file"));
        let transfer = Transfer::new();
        let expected = format!("{:x}", Sha256::digest(b"test"));
        for bad in ["short", "abc", "tEst"] {
            let mut output = Vec::new();
            assert!(transfer
                .copy(bad.as_bytes(), &mut output, 4, &expected)
                .is_err());
            assert!(output.len() <= 4);
        }
        let mut output = Vec::new();
        transfer.copy(b"test".as_slice(), &mut output, 4, &expected)?;
        assert_eq!(output, b"test");
        assert_eq!(transfer.bytes.load(Ordering::Relaxed), 4);
        transfer.cancel();
        let mut output = Vec::new();
        assert!(transfer
            .copy(b"test".as_slice(), &mut output, 4, &expected)
            .is_err());
        assert!(output.is_empty());
        Ok(())
    }

    #[test]
    fn rejects_incomplete_files_and_cleans_cancelled_install() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let library = Library::new(dir.path(), true);
        fs::create_dir(&library.directory)?;
        let file = library.directory.join(NAME);
        fs::write(&file, b"bad bytes")?;
        let partial = library.directory.join("off-19.part");
        fs::write(&partial, b"interrupted")?;
        let other = library.directory.join("other");
        fs::write(&other, b"untouched")?;
        assert_eq!(library.call("barcodeStatus", &json!([]))?["state"], "error");
        assert!(file.exists());
        let task = Arc::new(Transfer::new());
        *library.state.lock().unwrap() = State::Downloading(task.clone());
        assert_eq!(
            library.call("barcodeDownload", &json!([]))?["state"],
            "downloading"
        );
        assert_eq!(
            library.call("barcodeCancel", &json!([]))?["cancelling"],
            true
        );
        task.run(library.directory.clone(), library.state.clone());
        assert!(!partial.exists());
        assert!(!file.exists());
        assert!(other.exists());
        assert_eq!(
            library.call("barcodeStatus", &json!([]))?["state"],
            "missing"
        );
        Ok(())
    }

    #[test]
    fn search_waits_for_names_and_leaves_out_what_the_diary_has() -> Result<()> {
        let library = Library::new(Path::new("absent"), true);
        let none = |_: &str, _| panic!("Nothing was found");
        let ask = |typed: &str| json!([typed, "en-CA"]);
        for args in [
            json!([]),
            json!(["oats"]),
            json!([1, "en"]),
            ask(&"x".repeat(2000)),
        ] {
            assert!(library.search_beside(&args, none).is_err());
        }
        // Without the library there is nothing to wait for.
        let empty = json!({"preparing":false, "limited":false, "foods":[]});
        assert_eq!(library.search_beside(&ask("oats"), none)?, empty);
        assert!(!library.directory.exists());

        let dir = tempfile::tempdir()?;
        let library = Library::new(dir.path(), false);
        names::tests::library(&library.directory)?;
        let db = open(&library.directory.join(NAME))?;
        let names = Names::Building { again: false };
        *library.state.lock().unwrap() = State::Ready(Shelf { db, names });
        let waiting = library.search_beside(&ask("oat"), none)?;
        assert_eq!(waiting["preparing"], true);
        assert_eq!(
            library.find("04006381333931")?.unwrap().food.name,
            "Oat bar"
        );

        // The thread takes over from here.
        let mut state = library.state.lock().unwrap();
        state.shelf().names = library.index(false);
        drop(state);
        let found = library.search_now("oat", Some("CA"))?;
        let names: Vec<_> = found.foods.iter().map(|item| &item.food.name).collect();
        assert_eq!(names, ["Oat bar", "Oat milk", "Crème brûlée"]);
        let held = |method: &str, args: Value| {
            assert_eq!(method, "heldBarcodes");
            assert_eq!(
                args,
                json!([["04006381333931", "00036000291452", "00000096385074"]])
            );
            Ok(json!(["04006381333931", "00000096385074"]))
        };
        let found = library.search_beside(&ask("OAT"), held)?;
        assert_eq!(found["foods"].as_array().unwrap().len(), 1);
        assert_eq!(found["foods"][0]["description"], "Oat milk");
        assert_eq!(found["foods"][0]["gtin"], "00036000291452");
        Ok(())
    }

    #[test]
    fn an_index_that_cannot_be_read_is_made_again_once() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let library = Library::new(dir.path(), false);
        names::tests::library(&library.directory)?;
        let ready = |again| -> Result<()> {
            let db = open(&library.directory.join(NAME))?;
            // Nothing is attached, so the search fails.
            let names = Names::Ready { again };
            *library.state.lock().unwrap() = State::Ready(Shelf { db, names });
            Ok(())
        };
        ready(false)?;
        assert!(library.search("oat", None)?.preparing);
        assert_eq!(library.search_now("oat", None)?.foods.len(), 3);
        ready(true)?;
        let found = library.search("oat", None)?;
        assert!(!found.preparing && found.foods.is_empty());
        assert!(library.find("04006381333931")?.is_some());
        Ok(())
    }

    #[test]
    #[ignore = "downloads the 112 MB release from GitHub"]
    fn live_download_and_reopen_offline() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let library = Library::new(dir.path(), true);
        let task = Transfer::new();
        task.install(&library.directory, &library.state)?;
        assert_eq!(library.call("barcodeStatus", &json!([]))?["state"], "ready");
        let stored = library.call("barcodeLookup", &json!(["00000000001311"]))?;
        assert_eq!(stored["nutrients"]["1008"], 544.0);
        assert!(library.search_now("nutella", None)?.foods.len() > 5);
        drop(library);
        let offline = Library::new(dir.path(), false);
        assert_eq!(
            offline.call("barcodeDownload", &json!([]))?["state"],
            "ready"
        );
        assert_eq!(
            offline.call("barcodeLookup", &json!(["00000000001311"]))?,
            stored
        );
        Ok(())
    }
}
