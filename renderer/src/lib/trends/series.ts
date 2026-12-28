import type { TrendDay } from "./history";
import type { TrendMetric } from "./metrics";
import { NID, saturatedFatGrams } from "../nutrients";

export type Reading = number | null;
export type Reference = { label: string; value: number; color: string };
export type Series = ReturnType<typeof trendSeries>;
export type TrendReferences = Record<string, Pick<TrendMetric, "rda" | "ul">>;

export function trendSeries(rows: TrendDay[], start: number, count: number, metric: TrendMetric,
  calorieBudget?: number, waterTarget?: number, references?: TrendReferences) {
  const key = metric.nutrientId ?? metric.key;
  const { rda, ul } = references?.[key] ?? metric;
  const factor = key === "water" ? 0.001 : 1;
  const unit = key === "water" ? "L" : metric.unit;
  const label = key === "1079" ? "Fiber" : metric.label;
  const goals: Reference[] = [];
  // Never splice current-profile estimates into recorded history. On an
  // entirely pre-snapshot range they get their own explicit legend.
  const saturated = key === NID.SATURATED_FAT;
  const dynamic = key === NID.ENERGY || (saturated && (rda == null || ul == null));
  const energy = dynamic ? rows.slice(start, start + count) : [];
  const estimated = energy.length > 0 && !energy.some(d => Number.isFinite(d.values.budget));
  const field = estimated ? "estimated_budget" : "budget";
  const budgets = energy.some(d => Number.isFinite(d.values[field]))
    ? energy.map(d => {
      const kcal = d.values[field];
      if (!Number.isFinite(kcal)) return null;
      return saturated ? saturatedFatGrams(kcal) : kcal;
    })
    : null;
  if (key === "1008" && !budgets && calorieBudget && calorieBudget > 0) {
    goals.push({ label: "Budget", value: Math.round(calorieBudget), color: "var(--accent)" });
  }
  if (key === "water" && waterTarget && waterTarget > 0) {
    goals.push({ label: "Target", value: waterTarget * factor, color: "var(--accent)" });
  }
  if (rda && rda > 0) goals.push({ label: saturated ? "Target" : "RDA", value: rda, color: "var(--good)" });
  if (ul && ul > 0) goals.push({ label: "UL", value: ul, color: "var(--danger)" });

  // TrendDay is dense in calendar days, even when the selected key is absent.
  // Include up to six prior days so zooming doesn't shorten the first mean.
  const values: Reading[] = [];
  const means: Reading[] = [];
  const week: number[] = [];
  let sum = 0, logged = 0, low = Infinity, high = -Infinity;
  for (let i = Math.max(0, start - 6); i < start + count; i++) {
    const raw = rows[i].values[key];
    const value = Number.isFinite(raw) ? raw * factor : null;
    if (value === null) week.length = 0;
    else {
      week.push(value);
      if (week.length > 7) week.shift();
    }
    if (i < start) continue;
    values.push(value);
    means.push(week.length === 7 ? week.reduce((a, b) => a + b, 0) / 7 : null);
    if (value !== null) {
      low = Math.min(low, value);
      high = Math.max(high, value);
      logged++;
      sum += value;
    }
  }
  return { metric, unit, label, goals, values, means, budgets, estimated,
    low: logged ? low : null, high: logged ? high : null, average: logged ? sum / logged : null };
}

const numbers = new Intl.NumberFormat("en-US", { maximumFractionDigits: 1 });
const small = new Intl.NumberFormat("en-US", { maximumSignificantDigits: 3 });
export function reading(n: Reading) {
  if (n === null) return "—";
  if (n !== 0 && Math.abs(n) < 1) return small.format(n);
  return numbers.format(n);
}

const dateLabel = new Intl.DateTimeFormat("en-US", { day: "numeric", month: "short", timeZone: "UTC" });
const longLabel = new Intl.DateTimeFormat("en-US", { day: "numeric", month: "short", year: "numeric", timeZone: "UTC" });
export function dayLabel(date: string, year = false) {
  return (year ? longLabel : dateLabel).format(new Date(date + "T00:00:00Z"));
}

// Keep nearby targets on the graph. Distant ones stay in the legend rather
// than compressing daily variation to a thin stripe at the bottom.
export function domain(series: Series, focus: boolean, includeZero = false) {
  let min = series.low ?? 0, max = series.high ?? 1;
  for (const v of series.budgets ?? []) if (v !== null) {
    min = Math.min(min, v);
    max = Math.max(max, v);
  }
  if (focus) {
    for (const v of series.means) if (v !== null) {
      min = Math.min(min, v);
      max = Math.max(max, v);
    }
  }
  const span = Math.max(max - min, Math.abs(max) * 0.005, 0.01);
  let bottom = min - span * 0.15, top = max + span * 0.15;
  for (const { value } of series.goals) {
    if (value >= min - span * 0.35 && value <= max + span * 0.35) {
      bottom = Math.min(bottom, value - span * 0.12);
      top = Math.max(top, value + span * 0.12);
    }
  }
  const step = 10 ** Math.floor(Math.log10((top - bottom) / 5));
  const lo = Math.floor(bottom / step) * step;
  const hi = Math.ceil(top / step) * step;
  return includeZero ? [Math.min(0, min >= 0 ? 0 : lo), Math.max(0, hi)] : [min >= 0 ? Math.max(0, lo) : lo, hi];
}
