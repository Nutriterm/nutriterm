// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { NameInput, limitError } from "../src/app/app/diary/limits";
import { findMetric } from "../src/lib/trends/metrics";
import { trendSeries, domain } from "../src/lib/trends/series";
import { bindRoutes } from "./router";
import { defaults, parseAppearance, resolveTheme, themeIds, themes } from "../src/app/app/appearance/options";

afterEach(() => {
  vi.useRealTimers();
  history.replaceState(null, "", "/");
});

it("offers the same eight presets as mobile with textures off by default", () => {
  expect(themeIds.map(id => themes[id])).toEqual([
    "Sakura Glass", "Sakura CRT", "Classic Dark", "Classic Light", "Field Notes", "Citrus", "Ember", "Iris",
  ]);
  expect(defaults).toMatchObject({ theme: "sakura-glass", texture: "off" });
  for (const theme of themeIds) {
    const saved = { ...defaults, theme };
    expect(parseAppearance(JSON.stringify(saved))).toEqual(saved);
  }
});

it.each([
  ["sakura", "sakura-glass"], ["sakura-crt-pink", "sakura-crt"],
  ["midnight", "ember"], ["roygbiv", "sakura-glass"], ["blueprint", "sakura-glass"],
])("migrates %s to %s without discarding manual choices", (oldTheme, theme) => {
  const previous = { ...defaults, theme: oldTheme, accent: "mint", density: "compact", texture: "grain" };
  expect(resolveTheme(oldTheme)).toBe(theme);
  expect(parseAppearance(JSON.stringify(previous))).toEqual({ ...previous, theme });
  expect(parseAppearance(JSON.stringify({ ...previous, accent: "unlisted" }))).toBeNull();
});

it("rejects unrecognized themes in links and settings", () => {
  for (const theme of ["not-a-theme", "__proto__", null, 1]) {
    expect(resolveTheme(theme)).toBeNull();
    expect(parseAppearance(JSON.stringify({ ...defaults, theme }))).toBeNull();
  }
});

it("counts Unicode characters and preserves an unchanged legacy name", () => {
  const legacy = "🍒".repeat(181);
  expect(limitError("Meal name", "🍒".repeat(60))).toBe("");
  expect(limitError("Meal name", "🍒".repeat(61))).toContain("60");
  expect(limitError("Daily note", "🍒".repeat(10000))).toBe("");
  render(<NameInput label="Food name" defaultValue={legacy} />);
  const input = screen.getByRole("textbox") as HTMLInputElement;
  expect(input.checkValidity()).toBe(true);
  fireEvent.change(input, { target: { value: legacy + "A" } });
  expect(input.checkValidity()).toBe(false);
  expect(input.value).toBe(legacy + "A");
  fireEvent.change(input, { target: { value: "🍒".repeat(180) } });
  expect(input.checkValidity()).toBe(true);
});

it("keeps budget gaps and distinguishes a range of legacy estimates", () => {
  const metric = findMetric("nutrient:1008")!;
  const rows = [
    { date: "2026-01-01", values: { "1008": 2030, budget: 2200 } },
    { date: "2026-01-02", values: { "1008": 2020, estimated_budget: 2441 } },
    { date: "2026-01-03", values: { "1008": 2035, budget: 2600 } },
  ];
  const line = trendSeries(rows, 0, 3, metric);
  expect(line.budgets).toEqual([2200, null, 2600]);
  expect(line.estimated).toBe(false);
  expect(domain(line, false)[1]).toBeGreaterThanOrEqual(2600);
  const legacy = trendSeries(rows, 1, 1, metric);
  expect(legacy.budgets).toEqual([2441]);
  expect(legacy.estimated).toBe(true);
});

it("follows an idle today view after midnight but protects edits, selections and explicit past dates", () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date(2031, 4, 10, 23, 58));
  history.replaceState(null, "", "?tab=diary&date=2031-05-10");
  const refresh = vi.fn();
  const stop = bindRoutes(refresh, vi.fn());
  try {
    const { rerender } = render(<div data-diary-heading=""><input /></div>);
    screen.getByRole("textbox").focus();
    vi.setSystemTime(new Date(2031, 4, 11, 0, 1));
    fireEvent.focus(window);
    expect(refresh).not.toHaveBeenCalled();
    rerender(<div data-diary-heading=""><span data-unsaved="" /></div>);
    vi.advanceTimersByTime(31000);
    expect(refresh).not.toHaveBeenCalled();
    rerender(<div data-diary-heading=""><button aria-label="Clear diary selection" /></div>);
    fireEvent.focus(window);
    expect(refresh).not.toHaveBeenCalled();
    rerender(<div data-diary-heading="" />);
    fireEvent.focus(window);
    expect(refresh).toHaveBeenCalledTimes(1);
    expect(location.search).toContain("2031-05-11");
    history.replaceState(null, "", "?tab=diary&date=2031-05-09");
    vi.setSystemTime(new Date(2031, 4, 12, 0, 1));
    fireEvent.focus(window);
    expect(location.search).toContain("2031-05-09");
    expect(refresh).toHaveBeenCalledTimes(1);
  } finally {
    stop();
  }
});
