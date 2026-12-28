// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { shiftIsoDate } from "@/lib/iso-date";
import { TREND_METRICS } from "@/lib/trends/metrics";
import { useState } from "react";
import { TrendsCharts } from "./TrendsCharts";

const today = "2026-11-02";
const rows = Array.from({ length: 90 }, (_, i) => ({
  date: shiftIsoDate(today, i - 89),
  values: i === 88 ? {} as Record<string, number> : { weight: 70, "1008": 2000 + i, "1003": i, water: 0 },
}));
function Charts({ range = 30 }: { range?: number }) {
  const [offset, setOffset] = useState(0);
  const [focus, setFocus] = useState<number | null>(null);
  return <TrendsCharts rows={rows} visibleWindowDays={range} offset={offset} onPan={setOffset}
    setFocus={setFocus} focus={focus} ranges={null} calorieBudget={2000} waterTarget={2400} />;
}
const press = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
const plot = (name: string) => screen.getByRole("slider", { name: name + " day" });
beforeEach(() => {
  vi.clearAllMocks();
  window.localStorage.clear();
});

describe("Traces", () => {
  it("keeps six themed series and reference labels outside the plots", () => {
    render(<Charts />);
    expect(screen.getAllByRole("slider")).toHaveLength(6);
    expect(screen.getByRole("region", { name: "Energy" }).style.getPropertyValue("--ink")).toBe("var(--chart-1)");
    const legend = screen.getByRole("list", { name: "Energy reference lines" });
    expect(legend).toHaveTextContent("Budget 2,000");
    expect(legend).toHaveTextContent("RDA 2,000");
    expect(plot("Energy")).not.toContainElement(legend);
    expect(screen.getByRole("list", { name: "Water reference lines" })).toHaveTextContent("Target 2.4");
    expect(screen.getByRole("list", { name: "Iron reference lines" })).toHaveTextContent("UL 45");
    expect(screen.queryByRole("list", { name: "Weight reference lines" })).toBeNull();
  });

  it("retains isolated points when monthly traces omit daily dots", () => {
    const { rerender } = render(<Charts />);
    expect(plot("Energy").querySelectorAll("circle")).toHaveLength(1);
    expect(plot("Energy").querySelector("circle")).toHaveAttribute("cx", "100%");
    press("Focus on Energy");
    expect(plot("Energy").querySelectorAll('circle[fill="var(--ink)"]')).toHaveLength(29);
    press("Close Focus");
    rerender(<Charts range={7} />);
    expect(plot("Energy").querySelectorAll("circle")).toHaveLength(6);
  });

  it("scrubs a single date by keyboard and pointer without bridging gaps", () => {
    render(<Charts />);
    expect(plot("Water")).toHaveAttribute("aria-valuetext", "Nov 2, 2026, 0 L");
    fireEvent.keyDown(plot("Water"), { key: "ArrowLeft" });
    for (const el of screen.getAllByRole("slider")) expect(el).toHaveAttribute("aria-valuetext", "Nov 1, 2026, No log");
    fireEvent.keyDown(window, { key: "t" });
    expect(plot("Protein")).toHaveAttribute("aria-valuenow", "30");
    const el = plot("Energy");
    expect(el.querySelector("path[stroke]")?.getAttribute("d")?.match(/M/g)).toHaveLength(2);
    vi.spyOn(el, "getBoundingClientRect").mockReturnValue(new DOMRect(100, 20, 290, 80));
    fireEvent.pointerMove(el, { pointerType: "mouse", clientX: 190 });
    expect(plot("Weight")).toHaveAttribute("aria-valuenow", "10");
  });

  it("changes metrics, handles Escape in search, and restores saved choices and dots", () => {
    const first = render(<Charts />);
    press("Energy (kcal)");
    const input = screen.getByRole("searchbox");
    fireEvent.change(input, { target: { value: "caffeine" } });
    fireEvent.keyDown(input, { key: "Escape" });
    expect(screen.getByRole("button", { name: "Energy (kcal)" })).toHaveFocus();
    press("Energy (kcal)");
    expect(screen.getByRole("searchbox")).toHaveValue("");
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: "sodium" } });
    press("Sodium (mg)");
    press("Dotted traces");
    first.unmount();
    render(<Charts />);
    expect(plot("Sodium")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Dotted traces" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("list", { name: "Sodium reference lines" })).toHaveTextContent("UL 2,300");
  });

  it("gives every Focus row its own metric menu, separate from the row selection", () => {
    const { container } = render(<Charts />);
    press("Focus on Energy");
    const triggers = screen.getAllByRole("button", { name: /^Change metric for row / });
    expect(triggers).toHaveLength(6);
    for (const trigger of triggers) {
      fireEvent.click(trigger);
      expect(trigger).toHaveAttribute("aria-expanded", "true");
      expect(screen.getByRole("searchbox")).toHaveFocus();
      fireEvent.keyDown(screen.getByRole("searchbox"), { key: "Escape" });
      expect(trigger).toHaveFocus();
      expect(trigger).toHaveAttribute("aria-expanded", "false");
    }
    press("Change metric for row 6, Iron (mg)");
    const menu = within(screen.getByRole("group", { name: "Choose a metric" }));
    expect(menu.getAllByRole("button")).toHaveLength(TREND_METRICS.length);
    expect(menu.getByRole("button", { name: "Water (L)" })).toBeInTheDocument();
    expect(menu.getByRole("button", { name: "Water in food (g)" })).toBeInTheDocument();
    expect(container.querySelector("button :is(button,input,[role=slider])")).toBeNull();
    fireEvent.click(menu.getByRole("button", { name: "Sleep (h)" }));
    expect(screen.getByRole("button", { name: "Change metric for row 6, Sleep (h)" })).toHaveFocus();
    expect(plot("Energy")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /^Sleep —/ }));
    expect(plot("Sleep")).toBeInTheDocument();
  });

  it("updates the active chart and keeps the date and range while using the keyboard", () => {
    const { rerender } = render(<Charts />);
    press("Previous day");
    press("Previous day");
    press("Focus on Water");
    press("Change metric for row 3, Water (L)");
    const search = screen.getByRole("searchbox");
    fireEvent.change(search, { target: { value: "sodium" } });
    fireEvent.keyDown(search, { key: "ArrowDown" });
    const sodium = screen.getByRole("button", { name: "Sodium (mg)" });
    expect(sodium).toHaveFocus();
    fireEvent.keyDown(sodium, { key: "ArrowLeft" });
    fireEvent.keyDown(sodium, { key: "t" });
    fireEvent.keyDown(sodium, { key: "ArrowUp" });
    expect(search).toHaveFocus();
    fireEvent.keyDown(search, { key: "Enter" });
    expect(screen.getByRole("button", { name: "Change metric for row 3, Sodium (mg)" })).toHaveFocus();
    expect(plot("Sodium")).toHaveAttribute("aria-valuenow", "28");
    expect(screen.getAllByRole("slider")).toHaveLength(1);
    rerender(<Charts range={90} />);
    expect(plot("Sodium")).toHaveAttribute("aria-valuenow", "88");
    press("All charts");
    expect(screen.getAllByRole("slider")[2]).toBe(plot("Sodium"));
  });

  it("swaps an already displayed metric and restores both slots after navigation", () => {
    const first = render(<Charts />);
    press("Focus on Protein");
    press("Change metric for row 2, Protein (g)");
    const menu = within(screen.getByRole("group", { name: "Choose a metric" }));
    const weight = menu.getByRole("button", { name: "Weight (kg)" });
    expect(weight).toHaveAttribute("title", "Swap with row 4");
    expect(weight.querySelector("span")?.style.getPropertyValue("--ink")).toBe("var(--chart-4)");
    fireEvent.click(weight);
    expect(plot("Weight")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Change metric for row 4, Protein (g)" })).toBeInTheDocument();
    first.unmount();
    render(<Charts range={7} />);
    const plots = screen.getAllByRole("slider");
    expect(plots[1]).toBe(plot("Weight"));
    expect(plots[3]).toBe(plot("Protein"));
    expect(new Set(plots.map(p => p.getAttribute("aria-label"))).size).toBe(6);
  });

  it("restores legacy offsets and pages every chart together", () => {
    localStorage.setItem("nutriterm.trends.chart.0.endIndex", "345");
    const first = render(<Charts />);
    expect(plot("Weight")).toHaveAttribute("aria-valuetext", "Oct 13, 2026, 70 kg");
    press("Earlier period");
    expect(plot("Water")).toHaveAttribute("aria-valuetext", "Sep 13, 2026, 0 L");
    first.unmount();
    render(<Charts />);
    expect(plot("Weight")).toHaveAttribute("aria-valuetext", "Sep 13, 2026, 70 kg");
    press("Latest");
    expect(plot("Weight")).toHaveAttribute("aria-valuetext", "Nov 2, 2026, 70 kg");
  });

  it("shows the seven-day mean, switches Focus without moving the cursor, and returns with Escape", () => {
    render(<Charts />);
    press("Previous day");
    press("Previous day");
    press("Focus on Protein");
    expect(screen.getAllByRole("slider")).toHaveLength(1);
    expect(within(screen.getByRole("region", { name: "Protein" })).getByText(/7d avg/)).toHaveTextContent("7d avg 84");
    fireEvent.click(screen.getByRole("button", { name: /^Weight 70/ }));
    expect(plot("Weight")).toHaveAttribute("aria-valuenow", "28");
    press("Weight (kg)");
    fireEvent.keyDown(screen.getByRole("searchbox"), { key: "Escape" });
    expect(screen.getAllByRole("slider")).toHaveLength(1);
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.getAllByRole("slider")).toHaveLength(6);
    expect(plot("Protein")).toHaveAttribute("aria-valuenow", "28");
  });
});
