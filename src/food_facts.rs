//! Looks up one barcode on Open Food Facts, after a tap or with the switch
//! on, or a few words, only after a tap. The request carries the code or the
//! words and this version, nothing about the person. The switch belongs to the
//! device, outside the diary, backups and sync.
use crate::db::{MAX_BRAND_CHARS, MAX_FOOD_CHARS};
use crate::nutrition::{
    CARBOHYDRATE, ENERGY_KCAL, FIBER, PROTEIN, SATURATED_FAT, SODIUM, SUGAR, TOTAL_FAT,
};
use crate::packaged::{self, Packaged};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SERVER: &str = "https://world.openfoodfacts.org";
/// The product server has no search by name. This one belongs to them too.
const SEARCH: &str = "https://search.openfoodfacts.org";
const FIELDS: &str = "product_name,product_name_en,brands,categories_tags,nutrition_data_per,\
                      serving_quantity,serving_quantity_unit,nutriments";
const AGENT: &str = concat!(
    "Nutriterm/",
    env!("CARGO_PKG_VERSION"),
    " (contact@nutriterm.com)"
);
/// They allow ten searches a minute from one address.
const SEARCHES: usize = 8;
const MINUTE: Duration = Duration::from_secs(60);
const FOUND: usize = 30;
/// A long label is around 10 KB.
const LARGEST: u64 = 256 * 1024;
const KJ_PER_KCAL: f64 = 4.184;

/// Nutrient, its field in the reply, the most 100 g can hold and the factor
/// to our unit. The offline barcode library accepts the same amounts.
const NUTRIENTS: [(i64, &str, f64, f64); 8] = [
    (ENERGY_KCAL, "energy-kcal_100g", 900.0, 1.0),
    (PROTEIN, "proteins_100g", 100.0, 1.0),
    (TOTAL_FAT, "fat_100g", 100.0, 1.0),
    (CARBOHYDRATE, "carbohydrates_100g", 100.0, 1.0),
    (FIBER, "fiber_100g", 100.0, 1.0),
    (SUGAR, "sugars_100g", 100.0, 1.0),
    (SATURATED_FAT, "saturated-fat_100g", 100.0, 1.0),
    (SODIUM, "sodium_100g", 100.0, 1000.0),
];

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    G,
    /// As with the packaged drinks in the catalog, 1 ml counts as 1 g.
    Ml,
}

/// A label to review. Only what the reply states, so a missing nutrient stays
/// unknown. Without any nutrients there is just a name to start from.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Product {
    pub name: String,
    pub brand: String,
    /// Per 100 of `per`.
    pub nutrients: BTreeMap<i64, f64>,
    pub per: Unit,
    /// One serving, in `per`.
    pub serving: Option<f64>,
}

/// They answer 429 or 503 to too many requests, and a search over our own count
/// isn't sent. Nothing is asked again until the user does.
#[derive(Debug)]
pub struct Limited;

impl std::fmt::Display for Limited {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Open Food Facts limits requests. Try again in a minute.")
    }
}

impl std::error::Error for Limited {}

impl Product {
    /// On one line, with the brand unless the name already has it.
    pub fn title(&self) -> String {
        let known = self
            .name
            .to_lowercase()
            .contains(&self.brand.to_lowercase());
        match (self.name.is_empty(), self.brand.is_empty() || known) {
            (true, _) => self.brand.clone(),
            (_, true) => self.name.clone(),
            _ => format!("{} ({})", self.name, self.brand),
        }
    }
}

fn number(value: &Value) -> Option<f64> {
    let number = value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())?;
    number.is_finite().then_some(number)
}

/// Anyone can edit these names. Keep them to one line of ordinary text.
fn text(value: &Value, longest: usize) -> String {
    let unseen = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let words: Vec<&str> = value
        .as_str()
        .unwrap_or_default()
        .split(|c: char| c.is_whitespace() || c.is_control() || unseen(c))
        .filter(|word| !word.is_empty())
        .collect();
    let text: String = words.join(" ").chars().take(longest).collect();
    text.trim_end().to_owned()
}

fn read(body: &[u8], code: &str) -> Result<Option<Product>> {
    let reply: Value = serde_json::from_slice(body)?;
    match reply["status"].as_i64() {
        Some(0) => return Ok(None),
        Some(1) => {}
        _ => bail!("Unexpected reply"),
    }
    let digits = |code: &str| code.trim_start_matches('0').to_owned();
    ensure!(
        reply["code"].as_str().map(digits) == Some(digits(code)),
        "Expected the requested product"
    );
    let product = &reply["product"];
    ensure!(product.is_object(), "Expected a product");
    Ok(Some(label(product)))
}

/// The first brand. A product lists them in one text. A search result has their
/// tags, which can start with a language and have lost their capitals.
fn brand(brands: &Value) -> String {
    let first = brands
        .as_str()
        .map_or(&brands[0], |_| brands)
        .as_str()
        .and_then(|brands| brands.split(',').next())
        .unwrap_or_default();
    let brand = text(&first.into(), MAX_BRAND_CHARS);
    if brands.is_string() {
        return brand;
    }
    let brand = match brand.split_once(':') {
        Some((language, name))
            if language.len() == 2 && language.bytes().all(|c| c.is_ascii_lowercase()) =>
        {
            name.to_owned()
        }
        _ => brand,
    };
    if brand != brand.to_lowercase() {
        return brand;
    }
    let words = brand.replace('-', " ");
    let words = words.split_whitespace().map(|word| {
        let mut letters = word.chars();
        let first = letters.next().into_iter().flat_map(char::to_uppercase);
        first.chain(letters).collect::<String>()
    });
    words.collect::<Vec<_>>().join(" ")
}

fn label(product: &Value) -> Product {
    let facts = &product["nutriments"];
    // Some countries print only kilojoules.
    let kcal = number(&facts["energy-kcal_100g"]).or_else(|| {
        number(&facts["energy_100g"]).map(|kj| (kj / KJ_PER_KCAL * 10.0).round() / 10.0)
    });
    let mut nutrients = BTreeMap::new();
    for (id, field, most, factor) in NUTRIENTS {
        let amount = if id == ENERGY_KCAL {
            kcal
        } else {
            number(&facts[field])
        };
        if let Some(amount) = amount {
            if !(0.0..=most).contains(&amount) {
                // One impossible amount makes the others doubtful too.
                nutrients.clear();
                break;
            }
            nutrients.insert(id, amount * factor);
        }
    }
    // Many drinks say 100 g but mean 100 ml. Their serving gives them away. A
    // drink powder can have one in ml too, but holds far more energy.
    let beverage = product["categories_tags"]
        .as_array()
        .is_some_and(|tags| tags.iter().any(|tag| tag == "en:beverages"))
        && kcal.is_none_or(|kcal| kcal < 350.0);
    let ml = product["nutrition_data_per"] == "100ml"
        || product["serving_quantity_unit"] == "ml"
            && (product["nutrition_data_per"] == "serving" || beverage);
    let (per, unit) = if ml { (Unit::Ml, "ml") } else { (Unit::G, "g") };
    let name = text(&product["product_name"], MAX_FOOD_CHARS);
    Product {
        name: if name.is_empty() {
            text(&product["product_name_en"], MAX_FOOD_CHARS)
        } else {
            name
        },
        brand: brand(&product["brands"]),
        nutrients,
        per,
        serving: number(&product["serving_quantity"])
            .filter(|n| product["serving_quantity_unit"] == unit && (0.1..=5000.0).contains(n)),
    }
}

/// The products whose calories are known, each once.
fn read_found(body: &[u8]) -> Result<Vec<Packaged>> {
    let reply: Value = serde_json::from_slice(body)?;
    let hits = reply["hits"].as_array().context("Expected products")?;
    let mut seen = HashSet::new();
    let found = hits.iter().filter_map(|hit| {
        let code = match &hit["code"] {
            Value::Number(code) => code.to_string(),
            code => code.as_str()?.to_owned(),
        };
        let gtin = crate::barcode::normalize(&code)?;
        let mut food = label(hit);
        if food.name.is_empty() {
            food.name = Some(food.brand.clone())
                .filter(|brand| !brand.is_empty())
                .unwrap_or_else(|| "Unnamed product".into());
        }
        let known = food.nutrients.contains_key(&ENERGY_KCAL);
        (known && seen.insert(gtin.clone())).then_some(Packaged {
            gtin,
            food,
            country: None,
        })
    });
    Ok(found.take(FOUND).collect())
}

/// The body of a reply about a product or a search, or of a missing product.
fn get(url: &str, words: Option<&str>) -> Result<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .https_only(!url.starts_with("http://127.0.0.1:"))
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .into();
    let mut request = agent
        .get(url)
        .header("User-Agent", AGENT)
        .header("Accept", "application/json");
    if let Some(words) = words {
        request = request.query("q", words);
    }
    let mut response = request.call()?;
    match response.status().as_u16() {
        200 | 404 => {}
        429 | 503 => return Err(Limited.into()),
        _ => bail!("Open Food Facts is unavailable"),
    }
    let mut body = Vec::new();
    let reader = response.body_mut().as_reader();
    reader.take(LARGEST + 1).read_to_end(&mut body)?;
    ensure!(body.len() as u64 <= LARGEST, "Reply too large");
    Ok(body)
}

fn fetch(server: &str, code: &str) -> Result<Option<Product>> {
    let url = format!("{server}/api/v2/product/{code}?fields={FIELDS}");
    read(&get(&url, None)?, code)
}

fn fetch_found(server: &str, words: &str) -> Result<Vec<Packaged>> {
    let url = format!("{server}/search?page_size={FOUND}&boost_phrase=true&fields=code,{FIELDS}");
    read_found(&get(&url, Some(words))?)
}

/// `None` when Open Food Facts doesn't have the product. Takes up to eight
/// seconds, so never hold a diary or sync lock, or wait on the UI thread.
pub fn look_up(code: &str) -> Result<Option<Product>> {
    ensure!(
        code.len() == 14 && crate::normalize_barcode(code).as_deref() == Some(code),
        "Invalid barcode"
    );
    fetch(&server(SERVER)?, code)
}

/// The browser tests answer from this computer. Releases can't be redirected.
fn server(address: &str) -> Result<String> {
    #[cfg(debug_assertions)]
    if let Ok(server) = std::env::var("NUTRITERM_TEST_FOOD_FACTS") {
        ensure!(server.starts_with("http://127.0.0.1:"));
        return Ok(server);
    }
    Ok(address.to_owned())
}

/// Whether one more search stays under their limit. Counts it if so.
fn may_search(searched: &mut VecDeque<Instant>, now: Instant) -> bool {
    while searched.front().is_some_and(|at| now - *at >= MINUTE) {
        searched.pop_front();
    }
    let allowed = searched.len() < SEARCHES;
    if allowed {
        searched.push_back(now);
    }
    allowed
}

/// What can be searched for, or `None`. A barcode has a lookup of its own.
pub fn searchable(typed: &str) -> Option<String> {
    let words = packaged::words(typed);
    let length = 2..=200;
    let sendable = length.contains(&words.chars().count())
        && words.chars().any(char::is_alphabetic)
        && crate::normalize_barcode(typed).is_none();
    sendable.then_some(words)
}

/// Products for these words, in their order. Only ever for a tap or a key, and
/// never while typing. Punctuation and capitals would be commands to their
/// search, so only the words are sent. As slow as `look_up`.
pub fn search(typed: &str) -> Result<Vec<Packaged>> {
    static SEARCHED: Mutex<VecDeque<Instant>> = Mutex::new(VecDeque::new());
    let words = searchable(typed).context("Invalid search")?;
    let server = server(SEARCH)?;
    {
        let mut searched = SEARCHED.lock().unwrap_or_else(|e| e.into_inner());
        if !may_search(&mut searched, Instant::now()) {
            return Err(Limited.into());
        }
    }
    fetch_found(&server, &words)
}

/// Each program keeps a switch of its own. A browser sets the web host's.
#[derive(Clone, Copy)]
pub enum Client {
    Desktop,
    Web,
    Terminal,
}

#[derive(Deserialize, Serialize)]
struct Preference {
    always: bool,
}

impl Client {
    fn file(self) -> &'static str {
        match self {
            Self::Desktop => "desktop-barcodes.json",
            Self::Web => "web-barcodes.json",
            Self::Terminal => "tui-barcodes.json",
        }
    }

    /// Off unless the file clearly says otherwise.
    pub fn always(self, dir: &Path) -> bool {
        let mut saved = String::new();
        File::open(dir.join(self.file()))
            .and_then(|file| file.take(256).read_to_string(&mut saved))
            .is_ok_and(|_| serde_json::from_str(&saved).is_ok_and(|p: Preference| p.always))
    }

    pub fn set_always(self, dir: &Path, always: bool) -> Result<()> {
        fs::create_dir_all(dir)?;
        let path = dir.join(self.file());
        let staging = path.with_extension(uuid::Uuid::new_v4().to_string());
        let mut file = File::create_new(&staging)?;
        let result = file
            .write_all(&serde_json::to_vec(&Preference { always })?)
            .and_then(|_| fs::rename(&staging, path));
        if result.is_err() {
            let _ = fs::remove_file(staging);
        }
        Ok(result?)
    }

    pub fn call(self, dir: &Path, method: &str, args: &Value) -> Result<Value> {
        if method == "barcodeOnlineSearch" {
            return found(args, search);
        }
        self.run(dir, method, args, look_up)
    }

    fn run(
        self,
        dir: &Path,
        method: &str,
        args: &Value,
        look_up: impl FnOnce(&str) -> Result<Option<Product>>,
    ) -> Result<Value> {
        let args = args.as_array().context("Invalid barcode request.")?;
        match (method, &args[..]) {
            ("barcodeOnlineStatus", []) => Ok(json!({"always": self.always(dir)})),
            ("barcodeOnlineAlways", [Value::Bool(always)]) => {
                self.set_always(dir, *always)
                    .map_err(|_| anyhow::anyhow!("Could not save this setting."))?;
                Ok(json!(always))
            }
            ("barcodeOnlineLookup", [Value::String(code), Value::String(asked)]) => {
                // Another tab may have turned the switch off since.
                match asked.as_str() {
                    "tap" => {}
                    "always" if self.always(dir) => {}
                    "always" => return Ok(json!(false)),
                    _ => bail!("Invalid barcode request."),
                }
                match look_up(code) {
                    Ok(product) => Ok(serde_json::to_value(product)?),
                    Err(error) if error.is::<Limited>() => Ok(json!("limited")),
                    Err(_) => bail!("Could not reach Open Food Facts."),
                }
            }
            _ => bail!("Invalid barcode request."),
        }
    }
}

/// The page's search. It asks only when its button is used.
fn found(args: &Value, search: impl FnOnce(&str) -> Result<Vec<Packaged>>) -> Result<Value> {
    let Some([Value::String(typed)]) = args.as_array().map(Vec::as_slice) else {
        bail!("Invalid search.");
    };
    match search(typed) {
        Ok(foods) => Ok(foods.iter().map(Packaged::hit).collect()),
        Err(error) if error.is::<Limited>() => Ok(json!("limited")),
        Err(_) => bail!("Could not reach Open Food Facts."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::thread;

    const COLA: &str = "00067000104022";

    fn product_reply(product: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({"code": "0067000104022", "product": product, "status": 1}))
            .unwrap()
    }

    fn product(value: Value) -> Product {
        read(&product_reply(value), COLA).unwrap().unwrap()
    }

    /// Answer one request from this computer and return what was asked.
    fn answer(reply: Vec<u8>) -> (Result<Option<Product>>, String) {
        serve(reply, |server| fetch(server, COLA))
    }

    fn serve<T>(reply: Vec<u8>, ask: impl FnOnce(&str) -> T) -> (T, String) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let host = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut asked = String::new();
            let mut lines = BufReader::new(stream.try_clone().unwrap());
            while !asked.ends_with("\r\n\r\n") {
                assert!(lines.read_line(&mut asked).unwrap() > 0);
            }
            // A client that stops reading early closes the connection.
            let _ = stream.write_all(&reply);
            asked
        });
        (ask(&server), host.join().unwrap())
    }

    fn http(status: &str, body: &[u8]) -> Vec<u8> {
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        [head.as_bytes(), body].concat()
    }

    #[test]
    fn a_request_carries_the_barcode_and_nothing_about_the_person() {
        let (reply, asked) = answer(http(
            "200 OK",
            &product_reply(json!({"product_name": "Cola"})),
        ));
        assert_eq!(reply.unwrap().unwrap().name, "Cola");
        let mut lines: Vec<_> = asked.trim_end().lines().collect();
        assert_eq!(
            lines.remove(0),
            format!("GET /api/v2/product/{COLA}?fields={FIELDS} HTTP/1.1")
        );
        for line in lines {
            let (name, value) = line.split_once(": ").unwrap();
            match name.to_ascii_lowercase().as_str() {
                "host" => assert!(value.starts_with("127.0.0.1:")),
                "user-agent" => assert_eq!(value, AGENT),
                "accept" => assert_eq!(value, "application/json"),
                "accept-encoding" => assert_eq!(value, "gzip"),
                _ => panic!("unexpected header {line}"),
            }
        }
        assert!(AGENT.starts_with("Nutriterm/") && AGENT.ends_with(" (contact@nutriterm.com)"));
        assert!(SERVER.starts_with("https://"));
    }

    #[test]
    fn missing_products_differ_from_replies_that_cannot_be_trusted() {
        let missing =
            br#"{"code":"0067000104022","status":0,"status_verbose":"product not found"}"#;
        for status in ["404 Not Found", "200 OK"] {
            assert_eq!(answer(http(status, missing)).0.unwrap(), None);
        }
        let wrong = json!({"code": "0055000001311", "product": {"product_name": "x"}, "status": 1});
        let mut endless = product_reply(json!({"product_name": "Cola"}));
        endless.resize(LARGEST as usize + 1, b' ');
        for (status, body) in [
            ("500 Internal Server Error", &missing[..]),
            ("404 Not Found", b"<html>Sign in to this network</html>"),
            ("200 OK", b""),
            ("200 OK", b"{\"status\":1}"),
            (
                "200 OK",
                b"{\"code\":\"0067000104022\",\"product\":[],\"status\":1}",
            ),
            ("200 OK", &serde_json::to_vec(&wrong).unwrap()),
            ("200 OK", &endless),
        ] {
            assert!(answer(http(status, body)).0.is_err(), "{status}");
        }
        // Nothing follows a redirect, even one that stays on the same host.
        let elsewhere = b"HTTP/1.1 302 Found\r\nLocation: /elsewhere\r\nContent-Length: 0\r\n\r\n";
        assert!(answer(elsewhere.to_vec()).0.is_err());
        // Nobody is listening.
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = free.local_addr().unwrap();
        drop(free);
        assert!(fetch(&format!("http://{address}"), COLA).is_err());
    }

    #[test]
    fn too_many_requests_are_told_apart_and_not_repeated() {
        // Each listener answers once, so another request would find nobody.
        for status in ["429 Too Many Requests", "503 Service Unavailable"] {
            let (reply, _) = answer(http(status, b"<html>Slow down</html>"));
            assert!(reply.unwrap_err().is::<Limited>(), "{status}");
            let (reply, _) = serve(http(status, b""), |server| fetch_found(server, "oats"));
            assert!(reply.unwrap_err().is::<Limited>(), "{status}");
        }
        let (reply, _) = answer(http("500 Internal Server Error", b""));
        assert!(!reply.unwrap_err().is::<Limited>());

        let mut searched = VecDeque::new();
        let start = Instant::now();
        let mut at = |seconds| may_search(&mut searched, start + Duration::from_secs(seconds));
        assert!((0..8).all(&mut at));
        assert!(!at(8) && !at(59));
        assert!(at(60) && !at(60) && at(61));
    }

    #[test]
    fn a_search_carries_the_words_and_nothing_about_the_person() {
        let body = serde_json::to_vec(&json!({"hits": []})).unwrap();
        let words =
            searchable("  Crème \u{201c}BRÛLÉE\u{201d} AND (x:y) \\ 100% & more+ ").unwrap();
        assert_eq!(words, "crème brûlée and x y 100 more");
        let (reply, asked) = serve(http("200 OK", &body), |server| fetch_found(server, &words));
        assert!(reply.unwrap().is_empty());
        let mut lines: Vec<_> = asked.trim_end().lines().collect();
        let address = lines.remove(0);
        let (path, query) = address
            .strip_prefix("GET ")
            .and_then(|line| line.strip_suffix(" HTTP/1.1"))
            .and_then(|line| line.split_once('?'))
            .unwrap();
        assert_eq!(path, "/search");
        let query: BTreeMap<_, _> = query.split('&').filter_map(|p| p.split_once('=')).collect();
        let names: Vec<_> = query.keys().copied().collect();
        assert_eq!(names, ["boost_phrase", "fields", "page_size", "q"]);
        let sent = query["q"].replace("%20", " ").replace('+', " ");
        assert_eq!(sent, "cr%C3%A8me br%C3%BBl%C3%A9e and x y 100 more");
        for line in lines {
            let (name, value) = line.split_once(": ").unwrap();
            match name.to_ascii_lowercase().as_str() {
                "host" => assert!(value.starts_with("127.0.0.1:")),
                "user-agent" => assert_eq!(value, AGENT),
                "accept" => assert_eq!(value, "application/json"),
                "accept-encoding" => assert_eq!(value, "gzip"),
                _ => panic!("unexpected header {line}"),
            }
        }
        assert!(SEARCH.starts_with("https://"));
        for refused in ["", "a", " ?! ", "036000291452", "0670001", &"x".repeat(201)] {
            assert_eq!(searchable(refused), None, "{refused}");
        }
    }

    #[test]
    fn found_products_need_a_label_and_a_barcode() {
        let hit = |code: Value, more: Value| {
            let mut hit = json!({
                "code": code, "product_name": "Oat bar", "brands": ["xx:Quest"],
                "nutriments": {
                    "energy-kcal_100g": 380, "proteins_100g": 9, "fat_100g": 12,
                    "carbohydrates_100g": 60,
                },
            });
            for (key, value) in more.as_object().unwrap() {
                hit[key] = value.clone();
            }
            hit
        };
        let reply = json!({"hits": [
            hit(json!("0067000104022"), json!({})),
            hit(json!(67000104022_i64), json!({"product_name": "The same code"})),
            hit(json!("4006381333931"), json!({"product_name": "", "brands": ["coca-cola", "x"]})),
            hit(json!("0036000291452"), json!({"nutriments": {"proteins_100g": 9}})),
            hit(json!("0036000291452"), json!({"nutriments": {"energy-kcal_100g": 901}})),
            hit(json!("0036000291452"), json!({"nutriments": null})),
            hit(json!("123"), json!({})),
            hit(Value::Null, json!({})),
            "text",
        ]});
        let found = read_found(&serde_json::to_vec(&reply).unwrap()).unwrap();
        let names: Vec<_> = found
            .iter()
            .map(|item| {
                (
                    item.gtin.as_str(),
                    item.food.name.as_str(),
                    item.food.brand.as_str(),
                )
            })
            .collect();
        assert_eq!(
            names,
            [
                (COLA, "Oat bar", "Quest"),
                ("04006381333931", "Coca Cola", "Coca Cola"),
            ]
        );
        for bad in ["", "<html>", "[]", "{}", "{\"hits\":{}}"] {
            assert!(read_found(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_page_is_told_when_to_wait() {
        let search = |reply: fn() -> Result<Vec<Packaged>>| {
            found(&json!(["oats"]), move |typed| {
                assert_eq!(typed, "oats");
                reply()
            })
        };
        assert_eq!(search(|| Err(Limited.into())).unwrap(), "limited");
        assert_eq!(search(|| Ok(Vec::new())).unwrap(), json!([]));
        let failed = search(|| bail!("details")).unwrap_err().to_string();
        assert_eq!(failed, "Could not reach Open Food Facts.");
        let hits = search(|| Ok(vec![packaged::sample(COLA, "Oats", "", 380.0)])).unwrap();
        assert_eq!(
            (&hits[0]["gtin"], &hits[0]["kcal"]),
            (&json!(COLA), &json!(380.0))
        );
        for bad in [json!([]), json!(["a", "b"]), json!([7]), json!("oats")] {
            assert!(found(&bad, |_| panic!("asked")).is_err());
        }
        let dir = tempfile::tempdir().unwrap();
        let args = json!([COLA, "tap"]);
        let limited = |_: &str| Err(Limited.into());
        let reply = Client::Web.run(dir.path(), "barcodeOnlineLookup", &args, limited);
        assert_eq!(reply.unwrap(), "limited");
    }

    #[test]
    #[ignore = "asks Open Food Facts"]
    fn live_search() {
        let found = search("skyr").unwrap();
        for item in found.iter().take(5) {
            println!("{} {} | {}", item.gtin, item.food.name, item.food.brand);
        }
        assert!(found.len() > 5);
    }

    #[test]
    fn labels_keep_unknown_nutrients_unknown_and_drinks_in_ml() {
        let cola = product(json!({
            "product_name": "Coca-Cola", "brands": "Coca-Cola", "nutrition_data_per": "100ml",
            "serving_quantity": 355, "serving_quantity_unit": "ml",
            "nutriments": {
                "energy-kcal_100g": 39.4366, "proteins_100g": 0, "fat_100g": "0",
                "carbohydrates_100g": 10.9859, "sodium_100g": 0.007, "sugars_100g": null,
                "saturated-fat_100g": "traces", "caffeine_100g": 1000000,
            },
        }));
        assert_eq!((cola.per, cola.serving), (Unit::Ml, Some(355.0)));
        let ids: Vec<_> = cola.nutrients.keys().copied().collect();
        assert_eq!(ids, [PROTEIN, TOTAL_FAT, CARBOHYDRATE, ENERGY_KCAL, SODIUM]);
        assert_eq!(cola.nutrients[&PROTEIN], 0.0);
        assert!((cola.nutrients[&SODIUM] - 7.0).abs() < 1e-9);
        let reply = serde_json::to_value(&cola).unwrap();
        assert_eq!(reply["per"], "ml");
        assert_eq!(reply["nutrients"]["1008"], 39.4366);

        // An old drink label says 100 g. Ice cream and drink powders can have a
        // serving in ml as well, but theirs is right.
        for (per, tag, kcal, unit) in [
            ("100g", "en:beverages", 42, Unit::Ml),
            ("100g", "en:beverages", 380, Unit::G),
            ("100g", "en:ice-creams", 200, Unit::G),
            ("serving", "en:ice-creams", 200, Unit::Ml),
        ] {
            let label = product(json!({
                "nutrition_data_per": per, "categories_tags": ["en:foods", tag],
                "serving_quantity": 125, "serving_quantity_unit": "ml",
                "nutriments": {"energy-kcal_100g": kcal},
            }));
            assert_eq!(label.per, unit, "{per} {tag} {kcal}");
            let serving = (unit == Unit::Ml).then_some(125.0);
            assert_eq!(label.serving, serving, "{per} {tag} {kcal}");
        }
        // Only kilojoules are printed, and several brands are listed.
        let rusks = product(json!({
            "brands": "Example, Other", "nutriments": {"energy_100g": 1700},
        }));
        assert_eq!(rusks.brand, "Example");
        assert_eq!(rusks.nutrients, BTreeMap::from([(ENERGY_KCAL, 406.3)]));
        let oats = product(json!({
            "product_name": "", "product_name_en": " Rolled\n\u{202e}\u{1b}oats ", "brands": null,
            "nutrition_data_per": "serving", "serving_quantity": "40", "serving_quantity_unit": "g",
            "nutriments": {"energy-kcal_100g": 379},
        }));
        assert_eq!((oats.per, oats.serving), (Unit::G, Some(40.0)));
        assert_eq!(
            (oats.name.as_str(), oats.brand.as_str()),
            ("Rolled oats", "")
        );
        assert_eq!(oats.nutrients.len(), 1);
        // A serving in another unit can't be compared with the label.
        let other = json!({"nutrition_data_per": "100ml", "serving_quantity": 30, "serving_quantity_unit": "g"});
        assert_eq!(product(other).serving, None);
        let long = product(json!({"product_name": "é".repeat(500), "brands": "b".repeat(500)}));
        assert_eq!(long.name.chars().count(), MAX_FOOD_CHARS);
        assert_eq!(long.brand.len(), MAX_BRAND_CHARS);
    }

    #[test]
    fn a_label_without_usable_nutrition_still_names_the_food() {
        for nutriments in [
            json!(null),
            json!({}),
            json!([]),
            json!({"nova-group_100g": 4}),
            json!({"energy-kcal_100g": 39, "proteins_100g": -1}),
            json!({"energy-kcal_100g": 901, "proteins_100g": 1}),
            json!({"energy-kcal_100g": 39, "sodium_100g": 101}),
            json!({"energy-kcal_100g": "NaN"}),
            json!({"energy_100g": 4000, "proteins_100g": 1}),
        ] {
            let found = product(json!({"product_name": "Cola", "nutriments": nutriments}));
            assert_eq!(found.name, "Cola");
            assert!(found.nutrients.is_empty(), "{nutriments}");
        }
    }

    #[test]
    fn nothing_is_asked_without_a_tap_or_the_switch() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let cola = Product {
            name: "Cola".into(),
            brand: String::new(),
            nutrients: BTreeMap::new(),
            per: Unit::Ml,
            serving: None,
        };
        let never = |_: &str| -> Result<Option<Product>> { panic!("unexpected online lookup") };
        for client in [Client::Desktop, Client::Web, Client::Terminal] {
            let asked = std::cell::Cell::new(0);
            let online = |code: &str| {
                assert_eq!(code, COLA);
                asked.set(asked.get() + 1);
                Ok(Some(cola.clone()))
            };
            let status = || client.run(dir, "barcodeOnlineStatus", &json!([]), never);
            let set = |on: bool| client.run(dir, "barcodeOnlineAlways", &json!([on]), never);
            let by = |who: &str| json!([COLA, who]);

            assert_eq!(status()?, json!({"always": false}));
            assert!(!dir.join(client.file()).exists());
            let off = client.run(dir, "barcodeOnlineLookup", &by("always"), never)?;
            assert_eq!(off, false);
            let tapped = client.run(dir, "barcodeOnlineLookup", &by("tap"), online)?;
            assert_eq!((tapped["name"].as_str(), asked.get()), (Some("Cola"), 1));
            assert_eq!(status()?, json!({"always": false}), "a tap changes nothing");

            assert_eq!(set(true)?, true);
            assert_eq!(status()?, json!({"always": true}));
            client.run(dir, "barcodeOnlineLookup", &by("always"), online)?;
            assert_eq!(asked.get(), 2, "one request for one code");
            let gone = |_: &str| Ok(None);
            assert!(client
                .run(dir, "barcodeOnlineLookup", &by("always"), gone)?
                .is_null());
            let offline = |_: &str| bail!("dns failure for 192.0.2.1");
            let error = client.run(dir, "barcodeOnlineLookup", &by("tap"), offline);
            assert_eq!(
                error.unwrap_err().to_string(),
                "Could not reach Open Food Facts."
            );

            // A file that was cut short, or is anything else, means off.
            for broken in ["", "{\"always\":", "true", "{\"always\":1}", "[]"] {
                fs::write(dir.join(client.file()), broken)?;
                assert_eq!(status()?, json!({"always": false}), "{broken}");
            }
            set(true)?;
            set(false)?;
            assert_eq!(status()?, json!({"always": false}));
        }
        let mut files: Vec<_> = fs::read_dir(dir)?
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        assert_eq!(
            files,
            [
                "desktop-barcodes.json",
                "tui-barcodes.json",
                "web-barcodes.json"
            ]
        );
        for args in [json!([]), json!([COLA]), json!([COLA, "auto"]), json!({})] {
            let call = Client::Web.run(dir, "barcodeOnlineLookup", &args, never);
            assert!(call.is_err(), "{args}");
        }
        Ok(())
    }

    #[test]
    fn a_page_can_only_name_a_checked_barcode() {
        for code in [
            "",
            "67000104022",
            "00067000104023",
            "00067000104022?x=1",
            "../../../elsewh",
            "https://example",
        ] {
            assert_eq!(
                look_up(code).unwrap_err().to_string(),
                "Invalid barcode",
                "{code}"
            );
        }
    }
}
