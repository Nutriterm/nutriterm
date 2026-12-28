import { expect, it } from "vitest";
import { NID, NUTRIENTS } from "@/lib/nutrients";
import { TREND_METRICS } from "@/lib/trends/metrics";

// The log counts what was drunk, the nutrient what the food holds.
it("tells water in food from the water log", () => {
  expect(NUTRIENTS.find(n => n.id === NID.WATER)!.name).toBe("Water in food");
  const names = TREND_METRICS.map(metric => metric.label);
  expect(names.filter(name => name.startsWith("Water"))).toEqual(["Water", "Water in food"]);
});
