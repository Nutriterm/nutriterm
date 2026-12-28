// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-22.
use ratatui::style::{Color, Modifier, Style};

use crate::config::ThemeConfig;

// Indices are stored in existing diaries. Append new presets at the end.
pub const PRESET_NAMES: &[&str] = &[
    "warm-coffee",
    "lofi-night",
    "rose-pine",
    "catppuccin",
    "nord",
    "gruvbox",
    "terminal",
    "sakura",
];

// Only consult the advertised capabilities. No terminal queries or palette changes.
fn available_colors() -> u16 {
    let term = std::env::var("TERM").unwrap_or_default();
    if term == "dumb" || crossterm::style::Colored::ansi_color_disabled() {
        return 0;
    }
    if term.ends_with("-direct") || term == "xterm-kitty" {
        return u16::MAX;
    }
    crossterm::style::available_color_count()
}

pub struct Theme {
    pub bg: Color,
    pub fg: Color,
    pub fg_dim: Color,
    pub accent: Color,
    pub on_accent: Option<Color>,
    pub good: Color,
    pub warning: Color,
    pub danger: Color,
    pub over_limit: Color,
    pub border: Color,
    pub grid: Color,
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
        Self::resolve(config, None)
    }

    pub(crate) fn resolve(config: &ThemeConfig, saved: Option<usize>) -> Self {
        let mut theme = match config.preset.as_deref() {
            Some(name) => Self::from_preset(name),
            None => saved.map(Self::by_index).unwrap_or_default(),
        };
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
            "terminal" => Self::terminal(),
            "sakura" => Self::sakura(available_colors() == 256),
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

    pub(crate) fn apply_overrides(&mut self, config: &ThemeConfig) {
        for (slot, value) in [
            (&mut self.bg, &config.background),
            (&mut self.fg, &config.foreground),
            (&mut self.fg_dim, &config.foreground_dim),
            (&mut self.accent, &config.accent),
            (&mut self.good, &config.good),
            (&mut self.warning, &config.warning),
            (&mut self.danger, &config.danger),
            (&mut self.over_limit, &config.over_limit),
            (&mut self.border, &config.border),
            (&mut self.grid, &config.grid),
            (&mut self.highlight, &config.highlight),
            (&mut self.meal_breakfast, &config.meal_breakfast),
            (&mut self.meal_lunch, &config.meal_lunch),
            (&mut self.meal_dinner, &config.meal_dinner),
            (&mut self.meal_snacks, &config.meal_snacks),
        ] {
            if let Some(color) = value.as_deref().and_then(parse_color) {
                *slot = color;
            }
        }
        if let Some(ink) = config.on_accent.as_deref().and_then(parse_color) {
            self.on_accent = Some(ink);
        }
    }

    pub(crate) fn base(&self) -> Style {
        Style::new().fg(self.fg).bg(self.bg)
    }

    pub(crate) fn selected(&self) -> Style {
        if let Some(ink) = self.on_accent {
            return Style::new().fg(ink).bg(self.accent);
        }
        // Reset as a foreground selects the default *text* color. Reverse
        // video lets the terminal supply its actual background, light or dark.
        if self.preset_name == "terminal" || self.bg != Color::Reset || self.accent == Color::Reset
        {
            return self.base().fg(self.accent).add_modifier(Modifier::REVERSED);
        }
        Style::new().fg(Color::Black).bg(self.accent)
    }

    /// Notes and other quiet words of a popup. The dim color alone is too faint
    /// to read a sentence in.
    pub(crate) fn muted(&self) -> Color {
        match (self.fg, self.fg_dim) {
            (Color::Rgb(r, g, b), Color::Rgb(x, y, z)) => mix([r, g, b], [x, y, z], 60),
            _ => self.fg_dim,
        }
    }

    /// The bar behind the chosen row of a popup. ANSI colors have no shade that
    /// is sure to suit both light and dark terminals, so they get none.
    pub(crate) fn row(&self) -> Style {
        let bg = match (self.fg, self.bg) {
            (Color::Rgb(r, g, b), Color::Rgb(x, y, z)) => mix([r, g, b], [x, y, z], 16),
            // Light text is made for a dark terminal.
            (Color::Rgb(r, g, b), Color::Reset) => {
                let light = u16::from(r) + u16::from(g) + u16::from(b) > 382;
                mix([r, g, b], if light { [0; 3] } else { [255; 3] }, 25)
            }
            (_, Color::Indexed(grey @ 232..=249)) => Color::Indexed(grey + 3),
            _ => return Style::new(),
        };
        Style::new().bg(bg)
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

    // Nutriterm's Blossom palette, adapted from OldJobobo's Sakura Mochi
    // (MIT, see CREDITS.md). Use the fixed xterm cube and greys for 256-color
    // terminals. Slots 0–15 depend on the user's terminal theme.
    fn sakura(indexed: bool) -> Self {
        let color = |r, g, b, slot| {
            if indexed {
                Color::Indexed(slot)
            } else {
                Color::Rgb(r, g, b)
            }
        };
        let bg = color(0x0b, 0x0d, 0x11, 233);
        let accent = color(0xff, 0x6a, 0xa7, 205);
        let good = color(0x86, 0xbf, 0x86, 108);
        Self {
            bg,
            fg: color(0xff, 0xd0, 0xdc, 224),
            fg_dim: color(0x8b, 0xb0, 0xa4, 109),
            accent,
            on_accent: Some(bg),
            good,
            warning: color(0xd7, 0xbe, 0x96, 180),
            danger: color(0xf2, 0x38, 0x88, 204),
            over_limit: color(0xf4, 0xa9, 0x98, 216),
            border: color(0x5a, 0xa1, 0x5d, 71),
            grid: color(0x67, 0x82, 0x70, 65),
            highlight: color(0x8b, 0xdb, 0xe2, 116),
            meal_breakfast: color(0xe6, 0xd3, 0xb4, 187),
            meal_lunch: good,
            meal_dinner: accent,
            meal_snacks: color(0xcc, 0xa9, 0xf0, 183),
            preset_index: 7,
            preset_name: "sakura",
        }
    }

    fn terminal() -> Self {
        Self {
            bg: Color::Reset,
            fg: Color::Reset,
            fg_dim: Color::Indexed(8),
            accent: Color::Cyan,
            on_accent: None,
            good: Color::Green,
            warning: Color::Yellow,
            danger: Color::Red,
            over_limit: Color::Magenta,
            border: Color::Indexed(8),
            grid: Color::Indexed(8),
            highlight: Color::Blue,
            meal_breakfast: Color::Yellow,
            meal_lunch: Color::Green,
            meal_dinner: Color::Blue,
            meal_snacks: Color::Magenta,
            preset_index: 6,
            preset_name: "terminal",
        }
    }

    fn catppuccin() -> Self {
        Self {
            bg: Color::Reset,
            on_accent: None,
            grid: Color::Rgb(40, 40, 40),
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
            on_accent: None,
            grid: Color::Rgb(40, 40, 40),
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
            on_accent: None,
            grid: Color::Rgb(40, 40, 40),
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
            on_accent: None,
            grid: Color::Rgb(40, 40, 40),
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
            on_accent: None,
            grid: Color::Rgb(40, 40, 40),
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
            on_accent: None,
            grid: Color::Rgb(40, 40, 40),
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

/// `part` percent of one color, the rest of the other.
fn mix(one: [u8; 3], other: [u8; 3], part: u16) -> Color {
    let [r, g, b] = [0, 1, 2]
        .map(|i| (u16::from(one[i]) * part + u16::from(other[i]) * (100 - part)) / 100)
        .map(|n| n as u8);
    Color::Rgb(r, g, b)
}

fn parse_color(value: &str) -> Option<Color> {
    let value = value.trim().to_ascii_lowercase();
    if value == "default" {
        return Some(Color::Reset);
    }
    if let Some(index) = value.strip_prefix("ansi:") {
        return index.parse::<u8>().ok().map(Color::Indexed);
    }
    // Named ANSI slots, including white (slot 7) and bright black (slot 8).
    const NAMES: [&str; 8] = [
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    ];
    let (base, name) = match value.strip_prefix("bright-") {
        Some(name) => (8, name),
        None => (0, value.as_str()),
    };
    if let Some(i) = NAMES.iter().position(|&color| color == name) {
        return Some(Color::Indexed(base + i as u8));
    }
    parse_hex(&value)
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
    fn fresh_diary_uses_catppuccin_and_keeps_the_terminal_background() {
        let theme = Theme::from_config(&ThemeConfig::default());
        assert_eq!(theme.preset_name, "catppuccin");
        assert_eq!(theme.preset_index, 3);
        assert_eq!(theme.bg, Color::Reset);
        assert_eq!(theme.accent, Color::Rgb(249, 226, 175));
    }

    #[test]
    fn quiet_words_can_be_read_in_every_theme() {
        assert_eq!(Theme::catppuccin().muted(), Color::Rgb(166, 173, 200));
        for name in PRESET_NAMES {
            let theme = Theme::from_preset(name);
            let Color::Rgb(r, g, b) = theme.muted() else {
                assert_eq!(theme.muted(), theme.fg_dim, "{name}");
                continue;
            };
            // At least 4.5:1 on a dark gray.
            let light = [r, g, b].map(|c| (f64::from(c) / 255.0).powf(2.2));
            let light = 0.2126 * light[0] + 0.7152 * light[1] + 0.0722 * light[2];
            assert!(light + 0.05 > 4.5 * (0.0137 + 0.05), "{name}: {light}");
        }
    }

    #[test]
    fn sakura_matches_the_diary_example_and_supplies_its_own_background() {
        let theme = Theme::sakura(false);
        assert_eq!(theme.preset_name, "sakura");
        assert_eq!(theme.preset_index, 7);
        for (color, hex) in [
            (theme.bg, "#0b0d11"),
            (theme.fg, "#ffd0dc"),
            (theme.fg_dim, "#8bb0a4"),
            (theme.border, "#5aa15d"),
            (theme.grid, "#678270"),
            (theme.accent, "#ff6aa7"),
            (theme.highlight, "#8bdbe2"),
            (theme.good, "#86bf86"),
            (theme.warning, "#d7be96"),
            (theme.danger, "#f23888"),
            (theme.over_limit, "#f4a998"),
            (theme.meal_breakfast, "#e6d3b4"),
            (theme.meal_lunch, "#86bf86"),
            (theme.meal_dinner, "#ff6aa7"),
            (theme.meal_snacks, "#cca9f0"),
        ] {
            assert_eq!(Some(color), parse_hex(hex));
        }
        assert_eq!(theme.selected().fg, Some(theme.bg));
        assert_eq!(theme.selected().bg, Some(theme.accent));
    }

    #[test]
    fn sakura_supports_256_color_terminals() {
        let t = Theme::sakura(true);
        assert_eq!(t.preset_name, "sakura");
        assert_eq!(t.bg, Color::Indexed(233));
        assert_eq!(t.selected().fg, Some(t.bg));
        for color in [
            t.fg,
            t.fg_dim,
            t.border,
            t.grid,
            t.accent,
            t.highlight,
            t.good,
            t.warning,
            t.danger,
            t.over_limit,
            t.meal_breakfast,
            t.meal_lunch,
            t.meal_dinner,
            t.meal_snacks,
        ] {
            assert!(matches!(color, Color::Indexed(16..)));
            assert_ne!(color, t.bg);
        }
    }

    #[test]
    fn existing_diaries_and_color_only_configs_keep_their_base() {
        let mut config = ThemeConfig::default();
        for (index, name) in [
            "warm-coffee",
            "lofi-night",
            "rose-pine",
            "catppuccin",
            "nord",
            "gruvbox",
            "terminal",
        ]
        .iter()
        .enumerate()
        {
            let theme = Theme::resolve(&config, Some(index));
            assert_eq!(theme.preset_name, *name);
        }
        config.accent = Some("ansi:99".into());
        let legacy = Theme::from_config(&config);
        assert_eq!(legacy.preset_name, "catppuccin");
        assert_eq!(legacy.bg, Color::Reset);
        assert_eq!(legacy.accent, Color::Indexed(99));
        let saved = Theme::resolve(&config, Some(7));
        assert_eq!(saved.preset_name, "sakura");
        assert_eq!(saved.accent, legacy.accent);
    }

    #[test]
    fn pinned_sakura_allows_terminal_background_and_selection_override() {
        let mut config = ThemeConfig {
            preset: Some("sakura".into()),
            background: Some("default".into()),
            ..Default::default()
        };
        let theme = Theme::resolve(&config, Some(3));
        assert_eq!(theme.preset_name, "sakura");
        assert_eq!(theme.bg, Color::Reset);
        assert_eq!(theme.selected().fg, Some(Theme::from_preset("sakura").bg));
        config.on_accent = Some("ansi:2".into());
        let theme = Theme::from_config(&config);
        assert_eq!(theme.selected().fg, Some(Color::Indexed(2)));
    }

    #[test]
    fn test_all_presets_load() {
        for (i, name) in PRESET_NAMES.iter().enumerate() {
            let theme = Theme::from_preset(name);
            assert_eq!(theme.preset_name, *name);
            assert_eq!(theme.preset_index, i);
        }
    }

    #[test]
    fn terminal_uses_default_text_and_reverses_selection_for_light_and_dark() {
        let theme = Theme::from_preset("terminal");
        assert_eq!((theme.fg, theme.bg), (Color::Reset, Color::Reset));
        let selected = theme.selected();
        assert_eq!(selected.fg, Some(theme.accent));
        assert_eq!(selected.bg, Some(Color::Reset));
        assert!(selected.add_modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn ansi_slots_and_hex_are_unambiguous() {
        assert_eq!(parse_color(" Blue "), Some(Color::Indexed(4)));
        assert_eq!(parse_color("bright-white"), Some(Color::Indexed(15)));
        assert_eq!(parse_color("default"), Some(Color::Reset));
        assert_eq!(parse_color("ansi:0"), Some(Color::Indexed(0)));
        assert_eq!(parse_color("ansi:255"), Some(Color::Indexed(255)));
        assert_eq!(parse_color("123456"), Some(Color::Rgb(18, 52, 86)));
        for bad in ["ansi:256", "ansi:-1", "bright-pink", "ab€c", ""] {
            assert_eq!(parse_color(bad), None);
        }
    }

    #[test]
    fn dotfile_controls_all_roles() {
        let config: ThemeConfig = toml::from_str(
            r##"
                preset = "terminal"
                background = "default"
                foreground = "#ffffff"
                foreground_dim = "ansi:2"
                border = "ansi:3"
                grid = "ansi:4"
                highlight = "ansi:5"
                accent = "ansi:6"
                on_accent = "white"
                good = "ansi:8"
                warning = "ansi:9"
                danger = "ansi:10"
                over_limit = "ansi:11"
                meal_breakfast = "ansi:12"
                meal_lunch = "ansi:13"
                meal_dinner = "ansi:14"
                meal_snacks = "ansi:15"
            "##,
        )
        .unwrap();
        let t = Theme::from_config(&config);
        assert_eq!((t.bg, t.fg), (Color::Reset, Color::Rgb(255, 255, 255)));
        let colors = [
            t.fg_dim,
            t.border,
            t.grid,
            t.highlight,
            t.accent,
            t.on_accent.unwrap(),
            t.good,
            t.warning,
            t.danger,
            t.over_limit,
            t.meal_breakfast,
            t.meal_lunch,
            t.meal_dinner,
            t.meal_snacks,
        ];
        for (i, color) in colors.into_iter().enumerate() {
            assert_eq!(color, Color::Indexed(i as u8 + 2));
        }
        assert_eq!(t.selected().fg, t.on_accent);
        assert_eq!(t.selected().bg, Some(t.accent));
        assert!(!t.selected().add_modifier.contains(Modifier::REVERSED));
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
