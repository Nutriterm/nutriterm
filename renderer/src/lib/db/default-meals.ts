// The meals a date with no daily_meals rows shows. Every surface uses
// the same list: the apps' DEFAULT_DAILY_MEALS and the TUI's default
// meal template. A change to such a day's meals writes it first
// (ensure_daily_meals, migration 0049).
export const DEFAULT_MEALS: readonly string[] = ["Breakfast", "Lunch", "Dinner", "Snacks"];
