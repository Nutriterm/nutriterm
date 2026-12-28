export const APPEARANCE_KEY = "web_appearance";

export const themes = {
  "sakura-glass": "Sakura Glass",
  "sakura-crt": "Sakura CRT",
  classic: "Classic Dark",
  "classic-light": "Classic Light",
  paper: "Field Notes",
  citrus: "Citrus",
  ember: "Ember",
  iris: "Iris",
} as const;

export type Theme = keyof typeof themes;
export const themeIds = Object.keys(themes) as Theme[];

export const choices = {
  type: { auto: "Theme", sans: "Sans", mono: "Mono", pixel: "Terminal", serif: "Serif" },
  density: { auto: "Theme", compact: "Compact", relaxed: "Roomy" },
  corners: { auto: "Theme", square: "Square", soft: "Soft" },
  texture: { auto: "Theme", off: "Off", lines: "CRT", grain: "Grain", grid: "Grid" },
  accent: { auto: "Theme", rose: "Rose", amber: "Amber", mint: "Mint", sky: "Sky", violet: "Violet" },
} as const;

export type Appearance = { theme: Theme } & {
  [K in keyof typeof choices]: keyof (typeof choices)[K];
};

export const defaults: Appearance = {
  theme: "sakura-glass",
  type: "auto", density: "auto", corners: "auto", texture: "off", accent: "auto",
};

export function isTheme(id: unknown): id is Theme {
  return typeof id === "string" && Object.hasOwn(themes, id);
}

// Preserve bookmarked previews and saved customizations when a preset retires.
export function resolveTheme(id: unknown): Theme | null {
  if (id === "sakura" || id === "roygbiv" || id === "blueprint") return defaults.theme;
  if (id === "sakura-crt-pink") return "sakura-crt";
  if (id === "midnight") return "ember";
  return isTheme(id) ? id : null;
}

// The shared settings table can contain values from older or newer clients.
// Never turn stored strings into raw CSS or React props.
export function parseAppearance(raw: string | null): Appearance | null {
  if (!raw || typeof raw !== "string" || raw.length > 300) return null;
  try {
    const value = JSON.parse(raw);
    const theme = resolveTheme(value?.theme);
    if (!theme) return null;
    const fields = Object.keys(choices) as (keyof typeof choices)[];
    if (Object.keys(value).length !== fields.length + 1 ||
        fields.some(k => typeof value[k] !== "string" || !Object.hasOwn(choices[k], value[k]))) return null;
    return { ...value, theme };
  } catch {
    return null;
  }
}
