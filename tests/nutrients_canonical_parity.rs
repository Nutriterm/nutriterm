use std::collections::HashSet;

use nutriterm::nutrition::{
    nutrient_unit, CARB_BREAKDOWN, ESSENTIAL_AMINO_ACIDS, EXTRA_VITAMINS, FAT_BREAKDOWN,
    MACRO_NUTRIENTS, MINERAL_NUTRIENTS, OTHER_AMINO_ACIDS, OTHER_NUTRIENTS, VITAMIN_NUTRIENTS,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct CanonicalEntry {
    id: String,
    #[serde(default)]
    #[allow(dead_code)]
    name: String,
    unit: String,
}

#[derive(Deserialize)]
struct Canonical {
    sections: std::collections::BTreeMap<String, Vec<CanonicalEntry>>,
}

const CANONICAL_JSON: &str = include_str!("fixtures/nutrients-canonical.json");

fn load_canonical() -> Canonical {
    serde_json::from_str(CANONICAL_JSON).expect("canonical fixture parses")
}

fn assert_section_matches(
    section_name: &str,
    tui_section: &[(i64, &'static str)],
    canonical_entries: &[CanonicalEntry],
) {
    assert_eq!(
        tui_section.len(),
        canonical_entries.len(),
        "section `{section_name}` length: TUI has {} but canonical has {}",
        tui_section.len(),
        canonical_entries.len(),
    );
    for (i, ((tui_id, _tui_name), canonical_entry)) in
        tui_section.iter().zip(canonical_entries.iter()).enumerate()
    {
        assert_eq!(
            tui_id.to_string(),
            canonical_entry.id,
            "section `{section_name}` position {i}: TUI id {tui_id} != canonical id {}",
            canonical_entry.id,
        );
        let tui_unit = nutrient_unit(*tui_id);
        assert_eq!(
            tui_unit, canonical_entry.unit,
            "section `{section_name}` position {i} (id {tui_id}): TUI unit `{tui_unit}` != canonical unit `{}`",
            canonical_entry.unit,
        );
    }
}

#[test]
fn tui_section_arrays_match_canonical() {
    let canonical = load_canonical();
    let pairs: &[(&str, &[(i64, &'static str)])] = &[
        ("fats", FAT_BREAKDOWN),
        ("carbs", CARB_BREAKDOWN),
        ("essential_aa", ESSENTIAL_AMINO_ACIDS),
        ("other_aa", OTHER_AMINO_ACIDS),
        ("vitamins", VITAMIN_NUTRIENTS),
        ("carotenoids", EXTRA_VITAMINS),
        ("minerals", MINERAL_NUTRIENTS),
        ("other", OTHER_NUTRIENTS),
    ];
    for (section_name, tui_section) in pairs {
        let canonical_section = canonical
            .sections
            .get(*section_name)
            .unwrap_or_else(|| panic!("canonical missing section `{section_name}`"));
        assert_section_matches(section_name, tui_section, canonical_section);
    }
}

#[test]
fn tui_macro_view_contains_all_summary_nutrients() {
    // The TUI rolls Energy / Protein / Carbohydrate / Total Fat into its
    // own MACRO_NUTRIENTS view (alongside a curated subset of fats and
    // carbs). Verify the four canonical "summary" IDs are present so the
    // dashboard never silently drops one.
    let canonical = load_canonical();
    let summary_ids: HashSet<String> = canonical
        .sections
        .get("summary")
        .expect("canonical has `summary` section")
        .iter()
        .map(|e| e.id.clone())
        .collect();
    let macro_ids: HashSet<String> = MACRO_NUTRIENTS
        .iter()
        .map(|(id, _)| id.to_string())
        .collect();
    for id in &summary_ids {
        assert!(
            macro_ids.contains(id),
            "TUI MACRO_NUTRIENTS missing canonical summary id {id}",
        );
    }
}

#[test]
fn canonical_covers_every_tui_nutrient_exactly_once() {
    // Inverse check: nothing the TUI displays in a section array should
    // be absent from the canonical, and the canonical shouldn't carry
    // anything the TUI doesn't actually show.
    let canonical = load_canonical();
    let canonical_ids: HashSet<String> = canonical
        .sections
        .iter()
        .filter(|(name, _)| name.as_str() != "summary")
        .flat_map(|(_, entries)| entries.iter().map(|e| e.id.clone()))
        .collect();

    let tui_section_ids: HashSet<String> = [
        FAT_BREAKDOWN,
        CARB_BREAKDOWN,
        ESSENTIAL_AMINO_ACIDS,
        OTHER_AMINO_ACIDS,
        VITAMIN_NUTRIENTS,
        EXTRA_VITAMINS,
        MINERAL_NUTRIENTS,
        OTHER_NUTRIENTS,
    ]
    .iter()
    .flat_map(|section| section.iter().map(|(id, _)| id.to_string()))
    .collect();

    let extra_in_tui: Vec<&String> = tui_section_ids.difference(&canonical_ids).collect();
    let missing_from_tui: Vec<&String> = canonical_ids.difference(&tui_section_ids).collect();
    assert!(
        extra_in_tui.is_empty() && missing_from_tui.is_empty(),
        "TUI section arrays vs canonical (excluding `summary`):\n  extra in TUI: {:?}\n  missing from TUI: {:?}",
        extra_in_tui,
        missing_from_tui,
    );
}
