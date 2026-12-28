"use client";

import { memo, useId, useMemo, type PointerEvent } from "react";
import { dayLabel, domain, reading, type Reading, type Series } from "@/lib/trends/series";
import styles from "./Traces.module.css";
import type { ChartStyle } from "./ChartOptions";

export type Brush = { slot: number; pointer: number; anchor: number; edge: number; origin: number };
export type PlotSelection = {
  slot: number;
  brush: Brush | null;
  setBrush: (brush: Brush | null) => void;
  apply: (first: number, last: number) => void;
};

type Props = {
  dates: string[];
  series: Series;
  cursor: number;
  onSeek: (index: number) => void;
  mode: "trace" | "focus" | "mini";
  dots?: boolean;
  style?: ChartStyle;
  selection?: PlotSelection;
};

const x = (i: number, count: number) => (count === 1 ? 50 : 100 * i / (count - 1));
const y = (value: number, [lo, hi]: number[]) => 100 * (hi - value) / (hi - lo);
const pct = (v: number) => v + "%";

// Monotone cubic interpolation on equally spaced days. At extrema the
// tangent is flat. Elsewhere use the harmonic mean of the adjacent slopes.
// The curve goes through every reading without overshooting either endpoint.
function tangent(values: Reading[], i: number) {
  const before = values[i - 1], point = values[i]!, after = values[i + 1];
  if (before == null) return after == null ? 0 : after - point;
  if (after == null) return point - before;
  const a = point - before, b = after - point;
  return a * b > 0 ? 2 * a * b / (a + b) : 0;
}

// A new subpath after each blank day prevents both the line and the
// shaded area from suggesting a reading across a gap.
export function paths(values: Reading[], bounds: number[], markers: boolean) {
  let line = "", area = "", start = 0, part = "";
  const points: { x: number; y: number }[] = [];
  for (let i = 0; i < values.length; i++) {
    const v = values[i];
    if (v === null) continue;
    const px = x(i, values.length), py = y(v, bounds);
    if (!part) {
      start = i;
      part = "M";
    } else if (values.length <= 365) {
      const c1 = y(values[i - 1]! + tangent(values, i - 1) / 3, bounds);
      const c2 = y(v - tangent(values, i) / 3, bounds);
      part += "C" + x(i - 2 / 3, values.length).toFixed(3) + "," + c1.toFixed(3)
        + " " + x(i - 1 / 3, values.length).toFixed(3) + "," + c2.toFixed(3) + " ";
    } else part += "L";
    part += px.toFixed(3) + "," + py.toFixed(3);
    const last = values[i + 1] == null;
    if (markers || (last && start === i)) points.push({ x: px, y: py });
    if (last) {
      line += part;
      area += part + "V100H" + x(start, values.length).toFixed(3) + "Z";
      part = "";
    }
  }
  return { line, area, points };
}

// The paths remain unchanged as the linked cursor moves, even at 10 years.
const Ink = memo(function Ink({ series, bounds, mode, dots, style }: Pick<Props, "series" | "mode" | "dots" | "style"> & { bounds: number[] }) {
  const id = useId();
  const mini = mode === "mini", hero = mode === "focus";
  const fill = style?.fill ?? (dots ? "Dots" : "Fade");
  const bars = fill === "Bars";
  const daily = bars ? null : paths(series.values, bounds, !mini && !dots && series.values.length <= (hero ? 30 : 7));
  // One path for the whole range, including a decade of daily readings.
  const columns = bars ? series.values.map((v, i) => v === null ? "" :
    "M" + x(i, series.values.length).toFixed(3) + ",100V" + Math.min(99.4, y(v, bounds)).toFixed(3)
  ).join("") : null;
  const mean = hero ? paths(series.means, bounds, false) : null;
  const budget = series.budgets ? paths(series.budgets, bounds, false) : null;
  return <>
    <svg width="100%" height="100%" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
      {!mini && daily && fill === "Fade" && <>
        <defs>
          <linearGradient id={id} gradientUnits="userSpaceOnUse" x1="0" x2="0" y1="0" y2="100">
            <stop stopColor="var(--ink)" stopOpacity={hero ? 0.43 : 0.36} />
            <stop offset=".55" stopColor="var(--ink)" stopOpacity={hero ? 0.17 : 0.14} />
            <stop offset="1" stopColor="var(--ink)" stopOpacity="0.015" />
          </linearGradient>
        </defs>
        <path d={daily.area} fill={"url(#" + id + ")"} />
      </>}
      {columns && <path d={columns} stroke="var(--ink)" opacity=".78"
        strokeWidth={Math.min(4, 72 / Math.max(1, series.values.length - 1))} fill="none" />}
      {daily && fill === "Tint" && <path d={daily.area} fill="var(--ink)" opacity=".19" />}
      {!mini && series.goals.map(g => g.value >= bounds[0] && g.value <= bounds[1] && (
        <line key={g.label} x2="100" y1={y(g.value, bounds)} y2={y(g.value, bounds)}
          stroke={g.color} opacity=".7" vectorEffect="non-scaling-stroke" strokeDasharray="5 5" />
      ))}
      {daily && <path d={daily.line} className={mini || dots ? undefined : styles.line} stroke="var(--ink)" strokeWidth={hero ? 2.65 : mini ? 1.55 : 2.2}
        strokeDasharray={dots ? "0.2 3.8" : undefined} strokeLinecap={dots ? "square" : "round"}
        vectorEffect="non-scaling-stroke" fill="none" strokeLinejoin="round" />}
      {budget && <path d={budget.line} stroke="var(--accent)" strokeDasharray="3 4"
        vectorEffect="non-scaling-stroke" fill="none" strokeWidth="1.6" />}
      {mean && <path d={mean.line} stroke="var(--foreground)" strokeDasharray="5 5"
        vectorEffect="non-scaling-stroke" fill="none" strokeWidth="1.7" />}
    </svg>
    <svg width="100%" height="100%" aria-hidden="true">
      {daily?.points.map(p => <circle key={p.x} cx={pct(p.x)} cy={pct(p.y)} r={hero ? 2.8 : 1.8} fill="var(--ink)" />)}
      {mean?.points.map(p => <circle key={p.x} cx={pct(p.x)} cy={pct(p.y)} r="2" fill="var(--foreground)" />)}
      {budget?.points.map(p => <circle key={p.x} cx={pct(p.x)} cy={pct(p.y)} r="2" fill="var(--accent)" />)}
    </svg>
  </>;
});

function axis(value: number, delta: number) {
  const digits = Math.min(6, Math.max(0, 1 - Math.floor(Math.log10(delta))));
  return value.toLocaleString("en-US", { maximumFractionDigits: digits });
}

export function TracePlot({ series, dates, cursor, onSeek, mode, dots, selection, style }: Props) {
  const mini = mode === "mini", hero = mode === "focus";
  const bounds = useMemo(() => domain(series, hero, style?.zero), [series, hero, style?.zero]);
  const value = series.values[cursor];
  const left = pct(x(cursor, dates.length));
  const ticks = hero ? 5 : 3;
  const steps = Math.min(dates.length - 1, hero ? 6 : 3);
  const dateTicks = Array.from({ length: steps + 1 }, (_, i) => Math.round(i * (dates.length - 1) / (steps || 1)));
  const delta = (bounds[1] - bounds[0]) / (ticks - 1);
  const labels = Array.from({ length: ticks }, (_, i) => axis(bounds[1] - i * delta, delta));
  const brush = selection?.brush;
  const active = brush && brush.slot === selection?.slot;
  const first = brush ? Math.min(brush.anchor, brush.edge) : 0;
  const last = brush ? Math.max(brush.anchor, brush.edge) : 0;
  const selecting = first < last && last < dates.length;
  function indexAt(event: PointerEvent<HTMLDivElement>) {
    const rect = event.currentTarget.getBoundingClientRect();
    if (rect.width <= 0) return cursor;
    const pos = Math.min(1, Math.max(0, (event.clientX - rect.left) / rect.width));
    return Math.round(pos * (dates.length - 1));
  }
  function clear(event: PointerEvent<HTMLDivElement>) {
    if (active && brush?.pointer === event.pointerId) selection?.setBrush(null);
  }
  return <div className={mini ? styles.mini : styles.frame}
    style={mini ? undefined : { marginLeft: Math.max(...labels.map(l => l.length)) * 7 + 12 }}>
    <div className={styles.plot} {...(mini ? { "aria-hidden": true } : {
      role: "slider", tabIndex: 0, "aria-label": series.label + " day",
      "aria-valuemin": 1, "aria-valuemax": dates.length, "aria-valuenow": cursor + 1,
      "aria-valuetext": dayLabel(dates[cursor], true) + ", " + (value === null ? "No log" : reading(value) + " " + series.unit)
        + (series.budgets ? (series.estimated ? ", estimated budget " : ", recorded budget ") + reading(series.budgets[cursor]) : ""),
      "aria-description": selection ? "Drag to select dates or use the Custom date range button." : undefined,
      onPointerDown: (event: PointerEvent<HTMLDivElement>) => {
        if (event.button !== 0 || brush) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        const anchor = indexAt(event);
        selection?.setBrush({ slot: selection.slot, pointer: event.pointerId, anchor, edge: anchor, origin: event.clientX });
        onSeek(anchor);
      },
      onPointerMove: (event: PointerEvent<HTMLDivElement>) => {
        if (brush) {
          if (active && brush.pointer === event.pointerId) {
            const edge = Math.abs(event.clientX - brush.origin) >= 4 ? indexAt(event) : brush.anchor;
            if (edge !== brush.edge) selection?.setBrush({ ...brush, edge });
          }
        } else if (event.pointerType === "mouse" || event.currentTarget.hasPointerCapture(event.pointerId)) {
          onSeek(indexAt(event));
        }
      },
      onPointerCancel: clear,
      onLostPointerCapture: clear,
      onPointerUp: (event: PointerEvent<HTMLDivElement>) => {
        if (!active || brush?.pointer !== event.pointerId) return;
        clear(event);
        const end = indexAt(event);
        if (end !== brush.anchor && Math.abs(event.clientX - brush.origin) >= 4) {
          selection?.apply(Math.min(brush.anchor, end), Math.max(brush.anchor, end));
        }
      },
    })}>
      {!mini && <div aria-hidden="true" className={styles.axes}>
        {labels.map((label, i) => <span key={i} style={{ top: pct(x(i, ticks)) }}><b>{label}</b></span>)}
        {dateTicks.map((index, i) => <span key={i} data-tick={i} data-edge={i === 0 || i === steps} style={{ left: pct(x(index, dates.length)) }}>
          <b>{dates.length > 365 ? dates[index].slice(0, 7) : dayLabel(dates[index])}</b>
        </span>)}
      </div>}
      <Ink series={series} bounds={bounds} mode={mode} dots={dots} style={style} />
      {selecting && <div className={styles.brush} aria-hidden="true"
        style={{ left: pct(x(first, dates.length)), right: pct(100 - x(last, dates.length)) }}>
      </div>}
      {selecting && active && <b className={styles.brushLabel}
        style={{ left: "clamp(82px, " + pct(x((first + last) / 2, dates.length)) + ", 100% - 82px)" }}>
        {dayLabel(dates[first])} – {dayLabel(dates[last])} · {last - first + 1}d
      </b>}
      <span aria-hidden="true" className={styles.cursor} data-guide={style?.guide}
        style={{ left, border: style?.guide === "Soft" || style?.guide === "Ticks" ? "none" : undefined }}
        hidden={selecting}>
        {style?.guide === "Soft" && value !== null && <span className={styles.soft} style={{ top: pct(y(value, bounds)) }} />}
        {style?.guide === "Ticks" && <span className={styles.tick} />}
        {value !== null && <i style={{ top: pct(y(value, bounds)) }} />}
      </span>
      {!mini && series.average === null && <span className={styles.empty}>No data for these dates</span>}
    </div>
  </div>;
}
