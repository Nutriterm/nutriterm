import { NID } from "@/lib/nutrients";
import type { TrendMetric } from "@/lib/trends/metrics";

// Pass the variables themselves to Recharts. Changing themes then repaints
// existing SVGs, without disturbing an open picker or a panned range.
export const profileColors = {
  weight: "var(--chart-5)",
  sleep: "var(--chart-6)",
  bodyFat: "var(--chart-4)",
};

export function metricColor(metric: TrendMetric): string {
  if (metric.key === "weight" || metric.key === "sleep") return profileColors[metric.key];
  if (metric.key === "water") return "var(--chart-4)";
  if (metric.nutrientId === NID.ENERGY) return "var(--chart-1)";
  if (metric.nutrientId === NID.PROTEIN || metric.group === "essential_aa" || metric.group === "other_aa") return "var(--chart-2)";
  if (metric.nutrientId === NID.CARBS || metric.group === "carbs") return "var(--chart-3)";
  if (metric.nutrientId === NID.FAT || metric.group === "fats") return "var(--chart-4)";
  if (metric.group === "vitamins" || metric.group === "carotenoids") return "var(--chart-5)";
  if (metric.group === "minerals") return "var(--chart-6)";
  return "var(--chart-1)";
}

export const chartAxis = {
  stroke: "var(--border)",
  tick: { fill: "var(--text-dim)" },
  fontSize: 11,
};

export const chartTooltip = {
  contentStyle: {
    backgroundColor: "var(--surface)",
    color: "var(--foreground)",
    border: "1px solid var(--border)",
    borderRadius: "var(--control-radius)",
    boxShadow: "var(--tile-shadow)",
    fontSize: "12px",
    fontFamily: "var(--mono-font)",
  },
  labelStyle: { color: "var(--text-dim)" },
};
