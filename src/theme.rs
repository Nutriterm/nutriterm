use ratatui::style::Color;

use crate::config::ThemeConfig;

pub const PRESET_NAMES: &[&str] = &[
    "warm-coffee",
    "lofi-night",
    "rose-pine",
    "catppuccin",
    "nord",
    "gruvbox",
];

pub struct Theme {
    pub bg: Color,
    pub fg: Color,
    pub fg_dim: Color,
    pub accent: Color,
    pub good: Color,
    pub warning: Color,
    pub danger: Color,
    pub over_limit: Color,
    pub border: Color,
    pub highlight: Color,
    pub meal_breakfast: Color,
    pub meal_lunch: Color,
    pub meal_dinner: Color,
    pub meal_snacks: Color,
    pub preset_index: usize,
    pub preset_name: &'static str,
}

impl Theme {
    pub fn from_config(config: &ThemeConfig) -> Self {
        let preset_name = config.preset.as_deref().unwrap_or("catppuccin");
        let mut theme = Self::from_preset(preset_name);
        theme.apply_overrides(config);
        theme
    }

    pub fn from_preset(name: &str) -> Self {
        match name {
            "warm-coffee" => Self::warm_coffee(),
            "lofi-night" => Self::lofi_night(),
            "rose-pine" => Self::rose_pine(),
            "nord" => Self::nord(),
            "gruvbox" => Self::gruvbox(),
            _ => Self::catppuccin(),
        }
    }

    pub fn by_index(index: usize) -> Self {
        let i = index % PRESET_NAMES.len();
        let mut theme = Self::from_preset(PRESET_NAMES[i]);
        theme.preset_index = i;
        theme.preset_name = PRESET_NAMES[i];
        theme
    }

    fn apply_overrides(&mut self, config: &ThemeConfig) {
        if let Some(ref hex) = config.background {
            if let Some(c) = parse_hex(hex) {
                self.bg = c;
            }
        }
        if let Some(ref hex) = config.foreground {
            if let Some(c) = parse_hex(hex) {
                self.fg = c;
            }
        }
        if let Some(ref hex) = config.accent {
            if let Some(c) = parse_hex(hex) {
                self.accent = c;
            }
        }
        if let Some(ref hex) = config.good {
            if let Some(c) = parse_hex(hex) {
                self.good = c;
            }
        }
        if let Some(ref hex) = config.warning {
            if let Some(c) = parse_hex(hex) {
                self.warning = c;
            }
        }
        if let Some(ref hex) = config.danger {
            if let Some(c) = parse_hex(hex) {
                self.danger = c;
            }
        }
        if let Some(ref hex) = config.over_limit {
            if let Some(c) = parse_hex(hex) {
                self.over_limit = c;
            }
        }
    }

    #[cfg(test)]
    /// Return color based on nutrient intake vs RDA and upper limit:
    /// - Below RDA → fg_dim (gray)
    /// - At or above RDA, below UL → good (green)
    /// - Above UL → danger (red)
    pub fn rda_color(&self, pct: f64) -> Color {
        if pct >= 100.0 {
            self.good
        } else {
            self.fg_dim
        }
    }

    /// Color with upper limit awareness.
    /// `pct` is % of RDA, `amount` is actual intake, `ul` is upper limit.
    pub fn nutrient_color(&self, pct_of_rda: f64, amount: f64, ul: Option<f64>) -> Color {
        if let Some(upper) = ul {
            if amount > upper {
                return self.danger;
            }
        }
        if pct_of_rda >= 100.0 {
            self.good
        } else {
            self.warning
        }
    }

    // ── Presets ───────────────────────────────────────────

    fn catppuccin() -> Self {
        Self {
            bg: Color::Reset,
            fg: Color::Rgb(205, 214, 244),
            fg_dim: Color::Rgb(108, 112, 134),
            accent: Color::Rgb(249, 226, 175),
            good: Color::Rgb(166, 227, 161),
            warning: Color::Rgb(249, 226, 175),
            danger: Color::Rgb(243, 139, 168),
            over_limit: Color::Rgb(250, 179, 135),
            border: Color::Rgb(88, 91, 112),
            highlight: Color::Rgb(137, 180, 250),
            meal_breakfast: Color::Rgb(250, 179, 135),
            meal_lunch: Color::Rgb(166, 227, 161),
            meal_dinner: Color::Rgb(137, 180, 250),
            meal_snacks: Color::Rgb(245, 194, 231),
            preset_index: 3,
            preset_name: "catppuccin",
        }
    }

    fn warm_coffee() -> Self {
        Self {
            bg: Color::Reset,
            fg: Color::Rgb(210, 195, 172),
            fg_dim: Color::Rgb(100, 88, 72),
            accent: Color::Rgb(232, 168, 73),
            good: Color::Rgb(142, 192, 124),
            warning: Color::Rgb(232, 168, 73),
            danger: Color::Rgb(196, 108, 108),
            over_limit: Color::Rgb(212, 136, 106),
            border: Color::Rgb(120, 100, 80),
            highlight: Color::Rgb(232, 168, 73),
            meal_breakfast: Color::Rgb(232, 168, 73),
            meal_lunch: Color::Rgb(142, 192, 124),
            meal_dinner: Color::Rgb(130, 160, 185),
            meal_snacks: Color::Rgb(196, 136, 154),
            preset_index: 0,
            preset_name: "warm-coffee",
        }
    }

    fn lofi_night() -> Self {
        Self {
            bg: Color::Reset,
            fg: Color::Rgb(220, 200, 230),
            fg_dim: Color::Rgb(110, 78, 130),
            accent: Color::Rgb(255, 180, 100),
            good: Color::Rgb(150, 210, 150),
            warning: Color::Rgb(255, 180, 100),
            danger: Color::Rgb(230, 110, 140),
            over_limit: Color::Rgb(240, 150, 100),
            border: Color::Rgb(120, 80, 140),
            highlight: Color::Rgb(255, 180, 100),
            meal_breakfast: Color::Rgb(255, 180, 100),
            meal_lunch: Color::Rgb(150, 210, 150),
            meal_dinner: Color::Rgb(130, 150, 230),
            meal_snacks: Color::Rgb(240, 130, 170),
            preset_index: 1,
            preset_name: "lofi-night",
        }
    }

    fn rose_pine() -> Self {
        Self {
            bg: Color::Reset,
            fg: Color::Rgb(224, 222, 230),
            fg_dim: Color::Rgb(82, 78, 96),
            accent: Color::Rgb(246, 193, 119),
            good: Color::Rgb(156, 207, 216),
            warning: Color::Rgb(246, 193, 119),
            danger: Color::Rgb(235, 111, 146),
            over_limit: Color::Rgb(234, 177, 132),
            border: Color::Rgb(86, 82, 100),
            highlight: Color::Rgb(196, 167, 231),
            meal_breakfast: Color::Rgb(234, 177, 132),
            meal_lunch: Color::Rgb(156, 207, 216),
            meal_dinner: Color::Rgb(196, 167, 231),
            meal_snacks: Color::Rgb(235, 188, 186),
            preset_index: 2,
            preset_name: "rose-pine",
        }
    }

    fn nord() -> Self {
        Self {
            bg: Color::Reset,
            fg: Color::Rgb(229, 233, 240),
            fg_dim: Color::Rgb(76, 86, 106),
            accent: Color::Rgb(235, 203, 139),
            good: Color::Rgb(163, 190, 140),
            warning: Color::Rgb(235, 203, 139),
            danger: Color::Rgb(191, 97, 106),
            over_limit: Color::Rgb(208, 135, 112),
            border: Color::Rgb(76, 86, 106),
            highlight: Color::Rgb(136, 192, 208),
            meal_breakfast: Color::Rgb(235, 203, 139),
            meal_lunch: Color::Rgb(163, 190, 140),
            meal_dinner: Color::Rgb(94, 129, 172),
            meal_snacks: Color::Rgb(180, 142, 173),
            preset_index: 4,
            preset_name: "nord",
        }
    }

    fn gruvbox() -> Self {
        Self {
            bg: Color::Reset,
            fg: Color::Rgb(251, 241, 199),
            fg_dim: Color::Rgb(124, 111, 100),
            accent: Color::Rgb(250, 189, 47),
            good: Color::Rgb(184, 187, 38),
            warning: Color::Rgb(250, 189, 47),
            danger: Color::Rgb(251, 73, 52),
            over_limit: Color::Rgb(254, 128, 25),
            border: Color::Rgb(146, 131, 116),
            highlight: Color::Rgb(131, 165, 152),
            meal_breakfast: Color::Rgb(254, 128, 25),
            meal_lunch: Color::Rgb(184, 187, 38),
            meal_dinner: Color::Rgb(131, 165, 152),
            meal_snacks: Color::Rgb(211, 134, 155),
            preset_index: 5,
            preset_name: "gruvbox",
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::catppuccin()
    }
}

fn parse_hex(hex: &str) -> Option<Color> {
    let hex = hex.trim_start_matches('#');
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(Color::Rgb(r, g, b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ThemeConfig;

    #[test]
    fn test_default_theme_is_catppuccin() {
        let theme = Theme::default();
        assert_eq!(theme.preset_name, "catppuccin");
        assert_eq!(theme.preset_index, 3);
    }

    #[test]
    fn test_all_presets_load() {
        for name in PRESET_NAMES {
            let theme = Theme::from_preset(name);
            assert_eq!(theme.preset_name, *name);
        }
    }

    #[test]
    fn test_by_index_wraps() {
        let theme = Theme::by_index(0);
        assert_eq!(theme.preset_name, "warm-coffee");
        let theme = Theme::by_index(PRESET_NAMES.len());
        assert_eq!(theme.preset_name, "warm-coffee"); // wraps
        let theme = Theme::by_index(3);
        assert_eq!(theme.preset_name, "catppuccin");
    }

    #[test]
    fn test_unknown_preset_falls_back_to_catppuccin() {
        let theme = Theme::from_preset("nonexistent");
        assert_eq!(theme.preset_name, "catppuccin");
    }

    #[test]
    fn test_from_config_with_preset() {
        let config = ThemeConfig {
            preset: Some("nord".to_string()),
            ..Default::default()
        };
        let theme = Theme::from_config(&config);
        assert_eq!(theme.preset_name, "nord");
    }

    #[test]
    fn test_hex_override() {
        let config = ThemeConfig {
            accent: Some("#ff5500".to_string()),
            ..Default::default()
        };
        let theme = Theme::from_config(&config);
        assert_eq!(theme.accent, Color::Rgb(255, 85, 0));
    }

    #[test]
    fn test_parse_hex_valid() {
        assert_eq!(parse_hex("#ff0000"), Some(Color::Rgb(255, 0, 0)));
        assert_eq!(parse_hex("00ff00"), Some(Color::Rgb(0, 255, 0)));
    }

    #[test]
    fn test_parse_hex_invalid() {
        assert_eq!(parse_hex("short"), None);
        assert_eq!(parse_hex("#zzzzzz"), None);
    }

    #[test]
    fn test_rda_color_below() {
        let theme = Theme::default();
        let color = theme.rda_color(50.0);
        assert_eq!(color, theme.fg_dim); // below 100%
    }

    #[test]
    fn test_rda_color_met() {
        let theme = Theme::default();
        let color = theme.rda_color(100.0);
        assert_eq!(color, theme.good);
    }

    #[test]
    fn test_nutrient_color_below_rda() {
        let theme = Theme::default();
        let color = theme.nutrient_color(50.0, 50.0, Some(200.0));
        assert_eq!(color, theme.warning); // below RDA
    }

    #[test]
    fn test_nutrient_color_met_rda() {
        let theme = Theme::default();
        let color = theme.nutrient_color(100.0, 100.0, Some(200.0));
        assert_eq!(color, theme.good); // at RDA, below UL
    }

    #[test]
    fn test_nutrient_color_above_ul() {
        let theme = Theme::default();
        let color = theme.nutrient_color(150.0, 250.0, Some(200.0));
        assert_eq!(color, theme.danger); // above UL
    }

    #[test]
    fn test_parse_hex_rejects_non_ascii() {
        assert_eq!(parse_hex("#ff8000"), Some(Color::Rgb(255, 128, 0)));
        // Six bytes, but the cut at byte 2 or 4 would land inside a char.
        assert_eq!(parse_hex("#a€bc"), None);
        assert_eq!(parse_hex("ab€c"), None);
    }

    #[test]
    fn test_nutrient_color_no_ul() {
        let theme = Theme::default();
        let color = theme.nutrient_color(200.0, 200.0, None);
        assert_eq!(color, theme.good); // above RDA, no UL defined
    }
}
