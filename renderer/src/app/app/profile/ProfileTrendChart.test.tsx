// @vitest-environment jsdom
//
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, fireEvent, within } from "@testing-library/react";

// Mock recharts so the chart body renders deterministically in JSDOM
// (ResponsiveContainer without a real layout would render nothing,
// and we just need to verify the rest of the card around it).
vi.mock("recharts", () => {
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const Stub = ({ children }: any) => <div data-stub>{children}</div>;
  return {
    CartesianGrid: Stub,
    Line: ({ stroke, dot }: { stroke: string; dot: unknown }) => (
      <svg><path data-testid="trace" stroke={stroke} data-dots={!!dot} /></svg>
    ),
    LineChart: ({ children, data }: { children: React.ReactNode; data: unknown[] }) => (
      <div data-testid="series" data-rows={JSON.stringify(data)}>{children}</div>
    ),
    ReferenceDot: ({ x, y }: { x: string; y: number }) => <div data-testid="last">{x} {y}</div>,
    ResponsiveContainer: Stub,
    Tooltip: ({ formatter }: { formatter: (value: number) => string[] }) => (
      <div data-testid="hover">{formatter(7.6).join(" ")}</div>
    ),
    XAxis: Stub,
    YAxis: ({ domain }: { domain: number[] }) => <div data-testid="bounds">{domain.join(",")}</div>,
  };
});

import { ProfileTrendChart } from "./ProfileTrendChart";
import { ProfileTrendsSection } from "./ProfileTrendsSection";

const COMMON = {
  label: "Weight",
  unit: "kg",
  color: "var(--chart-5)",
  dates: dailySeries("2026-04-22", 60).map(row => row.date),
  brush: null,
  setBrush: vi.fn(),
  apply: vi.fn(),
  slotIndex: 0,
};

beforeEach(() => {
  if (typeof window !== "undefined") {
    window.localStorage.clear();
  }
});

afterEach(() => {
  if (typeof window !== "undefined") {
    window.localStorage.clear();
  }
});

/** Build a daily series of `n` points ending at `endIso`. */
function dailySeries(endIso: string, n: number): { date: string; value: number }[] {
  const out: { date: string; value: number }[] = [];
  const end = new Date(endIso + "T00:00:00Z");
  for (let i = n - 1; i >= 0; i--) {
    const d = new Date(end.getTime());
    d.setUTCDate(d.getUTCDate() - i);
    out.push({ date: d.toISOString().slice(0, 10), value: 70 + i * 0.1 });
  }
  return out;
}

/** Stub the drag-receiver div so JSDOM doesn't return zeros for
 *  bounding rect and so setPointerCapture doesn't blow up. */
function region(label = "Weight") {
  const drag = screen.getByRole("group", { name: label + " history" });
  const plot = drag.querySelector("[data-measurement-plot]")!;
  plot.getBoundingClientRect = () => new DOMRect(36, 8, 290, 122);
  drag.setPointerCapture = vi.fn();
  return drag;
}

function dragRange(from: number, to: number, label?: string, cancel?: string) {
  const drag = region(label);
  const event = { pointerId: 1, pointerType: "mouse", button: 0, isPrimary: true };
  fireEvent.pointerDown(drag, { ...event, clientX: from });
  fireEvent.pointerMove(drag, { ...event, clientX: to });
  if (cancel === "escape") fireEvent.keyDown(window, { key: "Escape" });
  if (cancel === "cancel") fireEvent.pointerCancel(drag, event);
  if (cancel === "lost") fireEvent.lostPointerCapture(drag, event);
  fireEvent.pointerUp(drag, { ...event, clientX: to });
}

describe("ProfileTrendChart — empty state", () => {
  it("keeps a saved measurement and Diary shortcut even if the chart has no readings", () => {
    render(<ProfileTrendChart {...COMMON} points={[]} latestPoint={{ date: "2010-04-22", value: 68 }} />);
    expect(screen.getByRole("link", { name: "68 kg" })).toHaveAttribute("href", "/app/diary");
    expect(screen.getByText("Latest · Apr 22")).toBeInTheDocument();
    expect(screen.getByText("No readings in the last ten years.")).toBeInTheDocument();
  });

  it("says there is no data, with nothing to follow or drag", () => {
    render(<ProfileTrendChart {...COMMON} label="Body Fat" unit="%" points={[]} />);
    expect(screen.getByRole("heading", { name: "Body Fat" })).toBeInTheDocument();
    expect(screen.getByText("No data")).toBeInTheDocument();
    expect(screen.queryByText(/Latest/)).not.toBeInTheDocument();
    expect(screen.queryByRole("link")).not.toBeInTheDocument();
    expect(screen.queryByRole("group")).not.toBeInTheDocument();
  });
});

describe("ProfileTrendChart — populated", () => {
  it("keeps close readings distinct and markers visible on sparse traces", () => {
    const { rerender } = render(<ProfileTrendChart {...COMMON} points={dailySeries("2026-04-22", 30)} />);
    expect(screen.getByTestId("bounds")).toHaveTextContent("69,74");
    expect(screen.getByTestId("trace")).toHaveAttribute("data-dots", "false");
    expect(screen.getByTestId("last")).toHaveTextContent("2026-04-22 70");
    rerender(<ProfileTrendChart {...COMMON} points={dailySeries("2026-04-22", 1)} />);
    expect(screen.getByTestId("bounds")).toHaveTextContent("69,71");
    expect(screen.getByTestId("trace")).toHaveAttribute("data-dots", "true");
  });

  const points = [
    { date: "2026-03-15", value: 78.2 },
    { date: "2026-04-01", value: 77.5 },
    { date: "2026-04-22", value: 77.0 },
  ];

  it("uses the theme's series colors for all three profile traces", () => {
    render(<ProfileTrendsSection weight={points} sleep={points} bodyFat={points} />);
    expect(screen.getAllByTestId("trace").map(el => el.getAttribute("stroke")))
      .toEqual(["var(--chart-5)", "var(--chart-2)", "var(--chart-4)"]);
  });

  it.each([
    ["kg", 77, "77 kg", "7.6 kg"],
    ["%", 17.94, "17.9%", "7.6%"],
    ["hr", 7.6, "7h 36m", "7h 36m"],
    ["hr", 7.9999, "8h 0m", "7h 36m"],
  ])("shows the latest value in %s, its date, and the same form on hover", (unit, value, text, hover) => {
    render(<ProfileTrendChart {...COMMON} unit={unit} points={[...points.slice(0, 2), { date: "2026-04-22", value }]} />);
    expect(screen.getByRole("link", { name: text })).toHaveAttribute("title", "Latest weight · edit in Diary");
    expect(screen.getByText("Latest · Apr 22")).toBeInTheDocument();
    expect(screen.getByTestId("hover")).toHaveTextContent(hover + " Weight");
  });
});

describe("Linked measurement dates", () => {
  const range = () => screen.getByRole("combobox", { name: "Period" });
  const button = (name: string) => screen.getByRole("button", { name });

  function charts() {
    const props = {
      weight: [{ date: "2026-03-24", value: 65.1 }, { date: "2026-04-10", value: 67.2 }],
      sleep: dailySeries("2026-04-22", 90),
      bodyFat: [{ date: "2026-03-29", value: 0 }],
    };
    const result = render(<div data-nutriterm=""><ProfileTrendsSection {...props} /></div>);
    fireEvent.change(range(), { target: { value: "30" } });
    return result;
  }
  function series() {
    return screen.getAllByTestId("series").map(node =>
      JSON.parse(node.getAttribute("data-rows")!) as { date: string; value: number | null }[]);
  }

  it("offers every period and custom dates, and remembers the period", () => {
    const { unmount } = charts();
    expect(within(range()).getAllByRole("option").map(option => option.textContent)).toEqual([
      "7 days", "30 days", "90 days", "6 months", "1 year", "2 years", "5 years", "10 years", "Custom",
    ]);
    fireEvent.change(range(), { target: { value: "365" } });
    expect(series()[0]).toHaveLength(365);
    unmount();
    render(<ProfileTrendsSection weight={[]} sleep={dailySeries("2026-04-22", 90)} bodyFat={[]} />);
    expect(range()).toHaveValue("365");
  });

  it("shows one inclusive calendar interval across sparse series with different last readings", () => {
    charts();
    expect(screen.getByRole("status")).toHaveTextContent("Mar 24 – Apr 22, 2026 · 30 days");
    for (const data of series()) {
      expect(data).toHaveLength(30);
      expect(data[0].date).toBe("2026-03-24");
      expect(data.at(-1)?.date).toBe("2026-04-22");
    }
    expect(series()[2][5].value).toBe(0);
    expect(series()[2][6].value).toBeNull();
  });

  it("previews all plots and commits a reverse range using the plot area, preserving the original samples", () => {
    const { container } = charts();
    const initial = series();
    const drag = region("Sleep");
    const event = { pointerId: 5, pointerType: "mouse", button: 0, isPrimary: true };
    fireEvent.pointerDown(drag, { ...event, clientX: 206 });
    fireEvent.pointerMove(drag, { ...event, clientX: 86 });
    expect(container.querySelectorAll("[data-measurement-plot] span")).toHaveLength(3);
    expect(screen.getByRole("status")).toHaveTextContent("Mar 29 – Apr 10, 2026 · 13 days");
    expect(series()).toEqual(initial);
    fireEvent.pointerUp(drag, { ...event, clientX: 86 });
    expect(series()).toEqual(initial.map(rows => rows.slice(5, 18)));
    expect(range()).toHaveValue("custom");
    dragRange(36, 180, "Body Fat");
    expect(series()[0].length).toBe(7);
    fireEvent.click(button("Undo"));
    expect(series()).toEqual(initial.map(rows => rows.slice(5, 18)));
    fireEvent.click(button("Reset"));
    expect(series()).toEqual(initial);
    expect(range()).toHaveValue("30");
  });

  it.each(["escape", "cancel", "lost"])("cancels a selection on %s", cancel => {
    charts();
    dragRange(76, 200, "Weight", cancel);
    expect(screen.queryByRole("button", { name: "Undo" })).not.toBeInTheDocument();
    expect(series()[0].length).toBe(30);
  });

  it("ignores right clicks and tiny movements", () => {
    charts();
    const plot = region();
    const right = { pointerId: 3, pointerType: "mouse", button: 2, isPrimary: true };
    fireEvent.pointerDown(plot, { ...right, clientX: 70 });
    fireEvent.pointerUp(plot, { ...right, clientX: 150 });
    dragRange(80, 83);
    expect(screen.queryByRole("button", { name: "Undo" })).not.toBeInTheDocument();
  });

  it("pans by a window, restores custom dates on reload and resets to the latest period", () => {
    const { unmount } = charts();
    fireEvent.click(button("Previous measurement window"));
    expect(series()[0].at(-1)?.date).toBe("2026-03-23");
    fireEvent.click(button("Next measurement window"));
    expect(series()[0].at(-1)?.date).toBe("2026-04-22");
    dragRange(96, 460);
    const selected = series()[1];
    expect(selected[0].date).toBe("2026-03-30");
    expect(selected.at(-1)?.date).toBe("2026-04-22");
    unmount();
    render(<ProfileTrendsSection weight={[]} sleep={dailySeries("2026-04-22", 90)} bodyFat={[]} />);
    expect(series()[0]).toEqual(selected);
    expect(range()).toHaveValue("custom");
    fireEvent.click(button("Reset"));
    expect(series()[0]).toHaveLength(30);
    expect(localStorage.getItem("nutriterm.profile.window")).toBeNull();
  });

  it("chooses dates from the keyboard, and only valid ones", () => {
    charts();
    fireEvent.change(range(), { target: { value: "custom" } });
    expect(screen.getByLabelText("From")).toHaveFocus();
    expect(screen.getByLabelText("From")).toHaveValue("2026-03-24");
    expect(screen.getByText("or drag on a chart")).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("From"), { target: { value: "2026-04-30" } });
    expect(button("Apply")).toBeDisabled();
    expect(screen.getByText("Start date must be on or before the end date.")).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("From"), { target: { value: "2026-04-01" } });
    fireEvent.change(screen.getByLabelText("Through"), { target: { value: "2026-04-10" } });
    fireEvent.click(button("Apply"));
    expect(series()[0].map(day => day.date)).toEqual(dailySeries("2026-04-10", 10).map(day => day.date));
    expect(screen.queryByLabelText("From")).not.toBeInTheDocument();
    expect(range()).toHaveFocus();
    // Custom is already chosen now, so the dates have a button of their own.
    fireEvent.click(button("Choose dates"));
    expect(screen.getByLabelText("Through")).toHaveValue("2026-04-10");
    fireEvent.change(screen.getByLabelText("Through"), { target: { value: "2026-04-22" } });
    fireEvent.keyDown(screen.getByLabelText("Through"), { key: "Escape" });
    expect(screen.queryByLabelText("From")).not.toBeInTheDocument();
    expect(range()).toHaveFocus();
    expect(series()[0]).toHaveLength(10);
  });

  it("goes back to the period when Custom is left without dates", () => {
    charts();
    fireEvent.change(range(), { target: { value: "custom" } });
    fireEvent.click(button("Open start calendar"));
    fireEvent.keyDown(button("Choose 2026-03-24"), { key: "Escape" });
    expect(screen.getByLabelText("From")).toBeInTheDocument();
    fireEvent.keyDown(screen.getByLabelText("From"), { key: "Escape" });
    expect(range()).toHaveValue("30");
    expect(localStorage.getItem("nutriterm.profile.window")).toBeNull();
  });
});
