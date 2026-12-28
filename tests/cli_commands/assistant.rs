//! `nutriterm mcp`, as an assistant starts it.
use crate::support::{Diary, DAY};
use serde_json::{json, Value};
use std::io::Write;
use std::process::Stdio;

/// Send these lines, close the input and return the replies in order.
fn exchange(diary: &Diary, args: &[&str], lines: &[String]) -> Vec<Value> {
    let mut child = diary
        .command()
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(lines.join("\n").as_bytes()).unwrap();
    drop(input);
    let out = child.wait_with_output().unwrap();
    let errors = String::from_utf8(out.stderr).unwrap();
    assert_eq!((out.status.code(), errors.as_str()), (Some(0), ""));
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}")))
        .collect()
}

fn ask(id: i64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

fn call(id: i64, name: &str, args: Value) -> String {
    ask(id, "tools/call", json!({"name": name, "arguments": args}))
}

#[test]
fn an_assistant_logs_into_the_same_diary() {
    let diary = Diary::sample();
    let replies = exchange(
        &diary,
        &["mcp"],
        &[
            ask(
                1,
                "initialize",
                json!({"protocolVersion": "2025-11-25", "capabilities": {}}),
            ),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
            call(2, "search_foods", json!({"query": "strawberries"})),
            call(
                3,
                "log_food",
                json!({"food_id": 100_001, "meal": "Lunch", "grams": 150, "date": DAY}),
            ),
        ],
    );
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-11-25");
    let foods = &replies[1]["result"]["structuredContent"]["foods"];
    assert_eq!(foods[0]["food_id"], 100_001);
    let done = &replies[2]["result"]["structuredContent"];
    // The other commands read the same entry and the same total.
    let list = diary.json(&["list", "--date", DAY]);
    let entry = list["entries"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (&entry["id"], &entry["calories"]),
        (&done["entry"]["entry_id"], &json!(48.0))
    );
    let day = diary.json(&["summary", "--date", DAY]);
    let total = done["day_totals"]["calories"]["amount"].as_f64().unwrap();
    let shown = day["totals"]["calories"].as_f64().unwrap();
    assert!((total - shown).abs() < 1.0, "{total} {shown}");
}

#[test]
fn reading_only_writes_nothing_and_a_new_diary_starts_quietly() {
    let diary = Diary::empty();
    let water = call(2, "log_water", json!({"amount_ml": 250}));
    let search = call(1, "search_foods", json!({"query": "strawberries"}));
    // The first start brings in the bundled foods.
    let replies = exchange(&diary, &["mcp", "--read-only"], &[search, water.clone()]);
    let foods = &replies[0]["result"]["structuredContent"]["foods"];
    assert!(!foods.as_array().unwrap().is_empty());
    assert_eq!(replies[1]["error"]["code"], -32602);
    let before = diary.records();
    exchange(
        &diary,
        &["--json", "mcp", "--read-only"],
        &[water.clone(), "garbage".into()],
    );
    assert_eq!(diary.records(), before);
    exchange(&diary, &["mcp"], &[water]);
    assert_ne!(diary.records(), before);
}
