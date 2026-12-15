use std::path::PathBuf;

use anyhow::Result;
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub display: DisplayConfig,
    pub theme: ThemeConfig,
    pub data_dir: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct DisplayConfig {
    pub default_view: String,
    pub date_format: String,
    pub units: String,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            default_view: "diary".to_string(),
            date_format: "iso".to_string(),
            units: "metric".to_string(),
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
    if config_path.exists() {
        let contents = std::fs::read_to_string(&config_path)?;
        let mut config: Config = toml::from_str(&contents)?;
        if let Some(Ok(rest)) = config.data_dir.as_ref().map(|path| path.strip_prefix("~")) {
            let home = dirs::home_dir().ok_or_else(|| {
                anyhow::anyhow!("Cannot expand ~ in data_dir. Specify an absolute directory.")
            })?;
            config.data_dir = Some(home.join(rest));
        }
        Ok(config)
    } else {
        Ok(Config::default())
    }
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
