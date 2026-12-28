// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { TrendsZoomControls } from "@/app/app/trends/TrendsZoomControls";
import { shiftIsoDate } from "@/lib/iso-date";
import type { MetricKey } from "@/lib/trends/metrics";
import type { TrendDay } from "@/lib/trends/history";

vi.mock("next/navigation", () => ({ useRouter: () => ({ push: vi.fn(), refresh: vi.fn() }) }));
vi.mock("@/lib/analytics/posthog-client", () => ({ captureEvent: vi.fn() }));
// The plots draw on a canvas. Only what they are given matters here.
vi.mock("@/app/app/trends/TrendsCharts", async original => ({
  ...await original<object>(),
  TrendsCharts: ({ rows, nutrients, onPicks, ranges }: {
    rows: TrendDay[]; nutrients: string[]; onPicks: (picks: MetricKey[]) => void; ranges: React.ReactNode;
  }) => <div>
    {ranges}
    <button onClick={() => onPicks(["nutrient:1008", "nutrient:1162"] as MetricKey[])}>Vitamin C</button>
    <output>{JSON.stringify({ nutrients, days: rows.length, first: rows[0].values, last: rows.at(-1)!.values })}</output>
  </div>,
}));

const latest = "2031-04-22";
const days = (count: number, values: Record<string, number>, end = latest) =>
  Array.from({ length: count }, (_, i) => ({ date: shiftIsoDate(end, i + 1 - count), values }));
const shown = () => JSON.parse(screen.getByRole("status", { hidden: true }).textContent!);

afterEach(() => vi.unstubAllGlobals());

it("reads a nutrient when a chart asks for it, and keeps it for longer ranges", async () => {
  const fetch = vi.fn();
  vi.stubGlobal("fetch", fetch);
  render(<TrendsZoomControls view={latest} customDates initialDays={days(30, { 1008: 2000, budget: 2100 })}
    nutrients={["1008"]} />);
  expect(fetch).not.toHaveBeenCalled();

  fetch.mockResolvedValueOnce(Response.json(days(30, { 1162: 80 })));
  fireEvent.click(screen.getByRole("button", { name: "Vitamin C" }));
  await waitFor(() => expect(shown()).toEqual({
    nutrients: ["1008", "1162"], days: 30,
    first: { 1008: 2000, budget: 2100, 1162: 80 }, last: { 1008: 2000, budget: 2100, 1162: 80 },
  }));
  expect(fetch.mock.calls.map(([url]) => url)).toEqual(["/app/trends/history?offset=0&days=30&nutrients=1162"]);

  fetch.mockResolvedValueOnce(Response.json(days(60, { 1008: 1900, 1162: 70 }, shiftIsoDate(latest, -30))));
  fireEvent.click(screen.getByRole("button", { name: "90 days" }));
  await waitFor(() => expect(shown()).toMatchObject({ days: 90, first: { 1008: 1900, 1162: 70 } }));
  expect(fetch.mock.calls.at(-1)![0]).toBe("/app/trends/history?offset=30&days=60&nutrients=1008,1162");
});
