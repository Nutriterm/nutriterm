//! Legal / disclaimer text shown in-app.
//!
//! Nutriterm is an informational tool, not medical advice. This module
//! centralizes the disclaimer copy rendered on first launch (as an
//! in-TUI overlay), in the Options → Legal panel, and in the
//! `nutriterm legal` CLI subcommand, so the source of truth lives in
//! one place.

/// Plain-text disclaimer with a box-drawn header and a "Press Enter"
/// footer. Originally the interactive first-run prompt; retained for
/// `--help`-style external surfaces and for the test harness that
/// pins the regulatory phrases. The interactive first-run experience
/// renders [`LEGAL_PANEL_LINES`] inside a Ratatui overlay instead.
pub const FIRST_RUN_PROMPT: &str = "\
================================================================================
  nutriterm — Disclaimer

  Nutriterm is an informational tool, not medical advice. Nothing it
  shows you (calorie targets, macro splits, BMR/TDEE estimates, nutrient
  recommendations, supplement entries, or weight goals) is a substitute
  for professional medical, nutritional, or dietary advice, diagnosis,
  or treatment.

  Consult a qualified healthcare professional before making changes to
  your diet, exercise routine, or supplement regimen.

  Food database accuracy is not guaranteed. Nutriterm relies on USDA
  FoodData Central and other third-party datasets, which contain
  errors, omissions, and approximations. Calorie and macro targets are
  estimates based on standard formulas that may not apply to you.

  Statements about foods, nutrients, or dietary supplements have not
  been evaluated by the FDA and are not intended to diagnose, treat,
  cure, or prevent any disease.

  Nutriterm is not intended for users under 18. It is not intended for
  anyone with a history of disordered eating or any condition that
  makes calorie counting harmful. If that's you, please step away from
  this tool and speak with a qualified professional.

  Nutriterm is provided AS IS without warranty of any kind.
  See DISCLAIMER.md for the full disclaimer.

================================================================================

Press Enter to acknowledge and continue, or Ctrl+C to exit.
";

/// Short first-launch notice. D opens the full panel before acknowledgement.
pub const FIRST_RUN_SUMMARY: &[&str] = &[
    "Nutriterm is an informational tool, not medical advice.",
    "Food data can be incomplete or inaccurate. Calorie and nutrient targets are estimates.",
    "Avoid calorie tracking if you have a history of disordered eating or tracking could harm you.",
    "Consult a qualified healthcare professional before changing your diet, exercise or supplements.",
];

/// Disclaimer lines shown in the Options → Legal panel. Long-form
/// version of the first-run prompt, formatted for the in-app overlay
/// (no box-drawing header, no "Press Enter" footer). Lines are wrapped
/// to fit comfortably inside a ~64-column overlay.
pub const LEGAL_PANEL_LINES: &[&str] = &[
    "Nutriterm — Disclaimer",
    "",
    "Nutriterm is an informational tool, not medical advice.",
    "Nothing it shows you (calorie targets, macro splits,",
    "BMR/TDEE estimates, nutrient recommendations, supplement",
    "entries, or weight goals) is a substitute for professional",
    "medical, nutritional, or dietary advice, diagnosis, or",
    "treatment.",
    "",
    "Consult a qualified healthcare professional before making",
    "changes to your diet, exercise routine, or supplement",
    "regimen.",
    "",
    "Food database accuracy is not guaranteed. Nutriterm relies",
    "on USDA FoodData Central and other third-party datasets,",
    "which contain errors, omissions, and approximations.",
    "Calorie and macro targets are estimates based on standard",
    "formulas that may not apply to you.",
    "",
    "Statements about foods, nutrients, or dietary supplements",
    "have not been evaluated by the FDA and are not intended to",
    "diagnose, treat, cure, or prevent any disease.",
    "",
    "Nutriterm is not intended for users under 18. It is not",
    "intended for anyone with a history of disordered eating or",
    "any condition that makes calorie counting harmful. If",
    "that's you, please step away from this tool and speak with",
    "a qualified professional.",
    "",
    "Nutriterm is provided AS IS without warranty of any kind.",
    "See DISCLAIMER.md for the full disclaimer.",
];

/// Setting key used to persist first-run acknowledgement in the
/// `app_settings` table. Changing this value would re-prompt existing
/// users on their next launch — don't change it lightly.
pub const ACK_SETTING_KEY: &str = "disclaimer_ack_at";
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_prompt_includes_required_phrases() {
        assert!(!FIRST_RUN_PROMPT.is_empty());
        assert!(FIRST_RUN_PROMPT.contains("not medical advice"));
        assert!(FIRST_RUN_PROMPT.contains("FDA"));
        assert!(FIRST_RUN_PROMPT.contains("AS IS"));
        assert!(FIRST_RUN_PROMPT.contains("Press Enter"));
    }

    #[test]
    fn legal_panel_lines_have_required_content_and_fit_overlay() {
        assert!(!LEGAL_PANEL_LINES.is_empty());
        // Spot-check that the regulatory must-haves are present in the
        // long-form panel, since dropping any of these would weaken the
        // disclaimer's legal protection.
        let joined: String = LEGAL_PANEL_LINES.join(" ");
        assert!(joined.contains("not medical advice"));
        assert!(joined.contains("FDA"));
        assert!(joined.contains("AS IS"));
        assert!(joined.contains("disclaimer"));
        // Keep every line short enough to fit the ~64-col legal overlay
        // with a 2-col indent on each side.
        for line in LEGAL_PANEL_LINES {
            assert!(line.len() <= 60, "legal line too long: {:?}", line);
        }
    }

    #[test]
    fn minimum_age_matches_the_terms() {
        let panel: String = LEGAL_PANEL_LINES.join(" ");
        for text in [FIRST_RUN_PROMPT, panel.as_str()] {
            assert!(text.contains("not intended for users under 18"));
            assert!(!text.contains("under 16"));
        }
    }

    #[test]
    fn ack_setting_key_is_stable() {
        // This key is persisted in user databases; changing it would
        // re-trigger the first-run prompt for existing users.
        assert_eq!(ACK_SETTING_KEY, "disclaimer_ack_at");
    }
}
