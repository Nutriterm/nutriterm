use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use nutriterm::import_csv::{parse_import, ImportSource};

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/imports")
}

fn load_fixture(source: &str, set: &str) -> HashMap<String, String> {
    let dir = fixture_root().join(source).join(set);
    let mut out = HashMap::new();
    for entry in fs::read_dir(&dir).expect("fixture dir exists") {
        let path = entry.expect("dir entry").path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".csv") {
            continue;
        }
        out.insert(name, fs::read_to_string(&path).expect("read fixture csv"));
    }
    out
}

/// Render `parsed` as JSON via serde, then re-parse + re-render to
/// canonicalise (whitespace-insensitive, key-order-stable, numeric
/// representation-stable). Fold whole numbers into integers so a
/// trailing `.0` doesn't affect comparisons with the reference data.
fn canonical_json<T: serde::Serialize>(value: &T) -> String {
    let mut v: serde_json::Value =
        serde_json::from_str(&serde_json::to_string(value).unwrap()).unwrap();
    fold_floats_to_ints(&mut v);
    serde_json::to_string_pretty(&v).unwrap()
}

/// Walk the tree; for every Number that's a float with zero
/// fractional part, replace it with the equivalent integer.
fn fold_floats_to_ints(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 {
                    *v = serde_json::Value::Number(serde_json::Number::from(f as i64));
                }
            }
        }
        serde_json::Value::Array(arr) => arr.iter_mut().for_each(fold_floats_to_ints),
        serde_json::Value::Object(map) => {
            map.values_mut().for_each(fold_floats_to_ints);
        }
        _ => {}
    }
}

fn load_expected(source: &str, set: &str) -> serde_json::Value {
    let path = fixture_root().join(source).join(set).join("expected.json");
    serde_json::from_str(&fs::read_to_string(&path).expect("expected.json exists"))
        .expect("expected.json parses")
}

#[test]
fn cronometer_minimal_matches_canonical_expected_json() {
    let files = load_fixture("cronometer", "minimal");
    let parsed = parse_import(ImportSource::Cronometer, files);
    let expected = load_expected("cronometer", "minimal");

    let parsed_json = canonical_json(&parsed);
    let expected_json = canonical_json(&expected);

    assert_eq!(
        parsed_json, expected_json,
        "Rust parser output diverged from canonical expected.json"
    );
}

#[test]
fn mfp_minimal_matches_canonical_expected_json() {
    let files = load_fixture("mfp", "minimal");
    let parsed = parse_import(ImportSource::Mfp, files);
    let expected = load_expected("mfp", "minimal");

    let parsed_json = canonical_json(&parsed);
    let expected_json = canonical_json(&expected);

    assert_eq!(
        parsed_json, expected_json,
        "Rust MFP parser output diverged from canonical expected.json"
    );
}

#[test]
fn loseit_minimal_matches_canonical_expected_json() {
    let files = load_fixture("loseit", "minimal");
    let parsed = parse_import(ImportSource::Loseit, files);
    let expected = load_expected("loseit", "minimal");

    let parsed_json = canonical_json(&parsed);
    let expected_json = canonical_json(&expected);

    assert_eq!(
        parsed_json, expected_json,
        "Rust LoseIt parser output diverged from canonical expected.json"
    );
}
