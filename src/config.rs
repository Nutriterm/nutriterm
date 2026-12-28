// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::de::IgnoredAny;
use serde::Deserialize;

/// Keys a table has no setting for: a typo, or a setting in the wrong table.
type Unknown = BTreeMap<String, IgnoredAny>;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub display: DisplayConfig,
    pub theme: ThemeConfig,
    pub data_dir: Option<PathBuf>,
    #[serde(flatten)]
    pub unknown: Unknown,
}

impl Config {
    /// Every key in the file that changes nothing, such as `theme.data_dir`.
    pub fn unknown_keys(&self) -> Vec<String> {
        let nested = [
            ("display", &self.display.unknown),
            ("theme", &self.theme.unknown),
        ];
        self.unknown
            .keys()
            .cloned()
            .chain(
                nested
                    .into_iter()
                    .flat_map(|(table, keys)| keys.keys().map(move |key| format!("{table}.{key}"))),
            )
            .collect()
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct DisplayConfig {
    pub default_view: String,
    pub date_format: String,
    pub units: String,
    #[serde(flatten)]
    pub unknown: Unknown,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            default_view: "diary".to_string(),
            date_format: "iso".to_string(),
            units: "metric".to_string(),
            unknown: Unknown::default(),
        }
    }
}

impl DisplayConfig {
    /// A short date is also used in chart axes and narrow diary labels.
    /// Only accept known patterns, so malformed directives cannot break rendering.
    pub(crate) fn date_pattern(&self, short: bool) -> &'static str {
        let (full, compact) = match self.date_format.trim().to_ascii_lowercase().as_str() {
            "us" | "mdy" | "mm/dd/yyyy" | "%m/%d/%y" => ("%m/%d/%Y", "%m/%d"),
            "eu" | "uk" | "dmy" | "dd/mm/yyyy" | "%d/%m/%y" => ("%d/%m/%Y", "%d/%m"),
            "dd.mm.yyyy" | "%d.%m.%y" => ("%d.%m.%Y", "%d.%m"),
            "dd-mm-yyyy" | "%d-%m-%y" => ("%d-%m-%Y", "%d-%m"),
            "long" => ("%B %-d, %Y", "%b %-d"),
            _ => ("%Y-%m-%d", "%m-%d"),
        };
        if short {
            compact
        } else {
            full
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub preset: Option<String>,
    pub background: Option<String>,
    pub foreground: Option<String>,
    pub foreground_dim: Option<String>,
    pub border: Option<String>,
    pub grid: Option<String>,
    pub highlight: Option<String>,
    pub accent: Option<String>,
    pub on_accent: Option<String>,
    pub good: Option<String>,
    pub warning: Option<String>,
    pub danger: Option<String>,
    pub over_limit: Option<String>,
    pub meal_breakfast: Option<String>,
    pub meal_lunch: Option<String>,
    pub meal_dinner: Option<String>,
    pub meal_snacks: Option<String>,
    #[serde(flatten)]
    pub unknown: Unknown,
}

pub fn config_path(path: Option<PathBuf>) -> PathBuf {
    path.unwrap_or_else(|| {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("~/.config"))
            .join("nutriterm")
            .join("config.toml")
    })
}

pub fn load_config(path: Option<PathBuf>) -> Result<Config> {
    let config_path = config_path(path);
    if !config_path.exists() {
        return Ok(Config::default());
    }
    let mut config: Config = std::fs::read_to_string(&config_path)
        .map_err(anyhow::Error::from)
        .and_then(|contents| Ok(toml::from_str(&contents)?))
        .with_context(|| format!("Can't read {}", config_path.display()))?;
    if let Some(Ok(rest)) = config.data_dir.as_ref().map(|path| path.strip_prefix("~")) {
        let home = dirs::home_dir().ok_or_else(|| {
            anyhow::anyhow!("Cannot expand ~ in data_dir. Specify an absolute directory.")
        })?;
        config.data_dir = Some(home.join(rest));
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = Config::default();
        assert_eq!(config.display.default_view, "diary");
        assert_eq!(config.display.date_format, "iso");
        assert_eq!(config.display.units, "metric");
        assert!(config.theme.preset.is_none());
        assert!(config.data_dir.is_none());
    }

    #[test]
    fn test_load_nonexistent_returns_default() {
        let config = load_config(Some(PathBuf::from("/nonexistent/path/config.toml"))).unwrap();
        assert_eq!(config.display.default_view, "diary");
    }

    #[test]
    fn unknown_keys_are_collected_from_every_table() {
        let config: Config = toml::from_str(
            r#"
            data_dri = "/diary"
            [display]
            unit = "imperial"
            units = "imperial"
            [theme]
            preset = "nord"
            data_dir = "/diary"
            [extra]
            date = 2031-03-10
        "#,
        )
        .unwrap();
        assert_eq!(
            config.unknown_keys(),
            ["data_dri", "extra", "display.unit", "theme.data_dir"]
        );
        assert_eq!(config.display.units, "imperial");
        assert_eq!(config.theme.preset.as_deref(), Some("nord"));
    }

    /// The example shows every setting, commented out.
    #[test]
    fn the_example_file_has_no_unknown_keys() {
        let setting = |line: &str| {
            line.ends_with('"')
                && line
                    .split_once(" = ")
                    .is_some_and(|(key, _)| !key.contains(' '))
        };
        let example: Vec<&str> = include_str!("../config.example.toml")
            .lines()
            .map(|line| line.strip_prefix("# ").unwrap_or(line))
            .filter(|line| line.starts_with('[') || setting(line))
            .collect();
        let config: Config = toml::from_str(&example.join("\n")).unwrap();
        assert_eq!(config.unknown_keys(), Vec::<String>::new());
        assert!(config.theme.meal_snacks.is_some());
    }

    #[test]
    fn test_parse_toml() {
        let toml_str = r##"
            [display]
            default_view = "dashboard"
            units = "imperial"

            [theme]
            preset = "nord"
            accent = "#ff0000"
        "##;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.display.default_view, "dashboard");
        assert_eq!(config.display.units, "imperial");
        assert_eq!(config.theme.preset.as_deref(), Some("nord"));
        assert_eq!(config.theme.accent.as_deref(), Some("#ff0000"));
    }

    #[test]
    fn test_partial_toml_uses_defaults() {
        let toml_str = r#"
            [theme]
            preset = "gruvbox"
        "#;
        let config: Config = toml::from_str(toml_str).unwrap();
        // display should use defaults
        assert_eq!(config.display.default_view, "diary");
        assert_eq!(config.display.units, "metric");
        assert_eq!(config.theme.preset.as_deref(), Some("gruvbox"));
    }
}
