"use client";

import Link from "next/link";
import { memo, useMemo, useRef, type PointerEvent, type ReactNode } from "react";
import {
  CartesianGrid,
  Line,
  LineChart,
  ReferenceDot,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import { formatShortDate } from "@/lib/format";
import { chartAxis, chartTooltip } from "../trends/chartTheme";
import type { PlotSelection } from "../trends/TracePlot";
import styles from "../trends/Chart.module.css";
import chart from "./Measurements.module.css";

export type TrendSample = { date: string; value: number };

type Props = Omit<PlotSelection, "slot"> & {
  label: string;
  icon?: ReactNode;
  unit: string;
  color: string;
  /** Sorted oldest to newest, one raw point per logged calendar day. */
  points: TrendSample[];
  latestPoint?: TrendSample | null;
  dates: string[];
  slotIndex: number;
};

// Recharts draws from the right edge of the Y axis to the right margin.
// Use that exact box for both pointer hit testing and the selection overlay.
const margin = { top: 8, right: 20, bottom: 0, left: 0 };
const yWidth = 30;
const xHeight = 26;

export function ProfileTrendChart({
  label, icon, unit, color, points, latestPoint, dates, slotIndex,
  brush, setBrush, apply,
}: Props) {
  const plot = useRef<HTMLDivElement>(null);
  const latest = latestPoint ?? points.at(-1);
  const active = brush?.slot === slotIndex;
  const first = brush ? Math.min(brush.anchor, brush.edge) : 0;
  const last = brush ? Math.max(brush.anchor, brush.edge) : 0;
  const selecting = last > first && last < dates.length;
  const count = dates.length - 1;

  function indexAt(event: PointerEvent<HTMLDivElement>) {
    const rect = plot.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0 || count <= 0) return null;
    return Math.round(count * Math.max(0, Math.min(1, (event.clientX - rect.left) / rect.width)));
  }
  function start(event: PointerEvent<HTMLDivElement>) {
    if (event.button !== 0 || brush || event.isPrimary === false) return;
    const anchor = indexAt(event);
    if (anchor === null) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    setBrush({ slot: slotIndex, pointer: event.pointerId, anchor, edge: anchor, origin: event.clientX });
  }
  function move(event: PointerEvent<HTMLDivElement>) {
    if (!active || brush.pointer !== event.pointerId) return;
    const edge = Math.abs(event.clientX - brush.origin) < 4 ? brush.anchor : indexAt(event);
    if (edge !== null && edge !== brush.edge) setBrush({ ...brush, edge });
  }
  function end(event: PointerEvent<HTMLDivElement>) {
    if (!active || brush.pointer !== event.pointerId) return;
    setBrush(null);
    const edge = indexAt(event);
    if (edge !== null && edge !== brush.anchor && Math.abs(event.clientX - brush.origin) >= 4) {
      apply(Math.min(brush.anchor, edge), Math.max(brush.anchor, edge));
    }
  }
  function cancel(event: PointerEvent<HTMLDivElement>) {
    if (active && brush.pointer === event.pointerId) setBrush(null);
  }

  return (
    <div className={`${styles.card} ${chart.trace}`}>
      <h3 style={{ color }}>{icon}{label}</h3>
      {latest ? (
        <Link href="/app/diary" className={chart.reading}
          title={`Latest ${label.toLowerCase()} · edit in Diary`}>
          {reading(latest.value, unit)}
        </Link>
      ) : <span className={chart.reading}>—</span>}
      {points.length === 0 ? (
        <div className={`${chart.graph} ${chart.blank}`}>
          {latest && "No readings in the last ten years."}
        </div>
      ) : (
        <div role="group" aria-label={label + " history"} className={chart.graph}
          onPointerDown={start} onPointerMove={move} onPointerUp={end}
          onPointerCancel={cancel} onLostPointerCapture={cancel}>
          <Trace {...{ label, unit, color, points, dates, selecting }} />
          <div ref={plot} aria-hidden="true" data-measurement-plot=""
            className={chart.plot} style={{ top: margin.top, right: margin.right, bottom: xHeight, left: yWidth, color }}>
            {selecting && <span className={chart.selection}
              style={{ left: first * 100 / count + "%", right: (count - last) * 100 / count + "%" }} />}
          </div>
        </div>
      )}
      <p>{latest ? "Latest · " + formatShortDate(latest.date) : "No data"}</p>
    </div>
  );
}

// Keep the line still while a drag previews the same dates on all three charts.
const Trace = memo(function Trace({
  label, unit, color, points, dates, selecting,
}: Pick<Props, "label" | "unit" | "color" | "points" | "dates"> & { selecting: boolean }) {
  const visible = useMemo(() => {
    const readings = new Map(points.map(p => [p.date, p.value]));
    return dates.map(date => ({ date, value: readings.get(date) ?? null }));
  }, [points, dates]);
  const ticks = useMemo(() => evenTicks(visible), [visible]);
  const logged = visible.filter(point => point.value !== null);
  const last = logged.at(-1);
  const domain = useMemo<[number, number]>(() => {
    let min = Infinity, max = -Infinity;
    for (const { value } of visible) {
      if (value === null || !Number.isFinite(value)) continue;
      min = Math.min(min, value);
      max = Math.max(max, value);
    }
    if (!Number.isFinite(min)) return [0, 1];
    const pad = Math.max(1, (max - min) * 0.1);
    return [Math.max(0, Math.floor(min - pad)), Math.ceil(max + pad)];
  }, [visible]);

  return <>
    <ResponsiveContainer width="100%" height="100%">
      <LineChart data={visible} margin={margin}>
        <CartesianGrid vertical={false} strokeDasharray="var(--grid-dash)" stroke="var(--border)" />
        <XAxis {...chartAxis} dataKey="date" height={xHeight} ticks={ticks}
          interval="preserveStartEnd" minTickGap={12}
          tickFormatter={(v: string) => formatTick(v, dates.length)} />
        <YAxis {...chartAxis} width={yWidth} domain={domain} tickCount={4} allowDecimals={false} />
        <Tooltip {...chartTooltip} active={selecting ? false : undefined}
          cursor={{ stroke: "var(--text-dim)", strokeDasharray: "2 2" }}
          formatter={(value) => [reading(Number(value), unit), label]} />
        <Line type="monotone" dataKey="value" stroke={color} strokeWidth="var(--trace-width)"
          dot={logged.length <= 8 ? { fill: color, r: 2 } : false}
          activeDot={{ r: 4, fill: color, stroke: "var(--surface)" }}
          isAnimationActive={false} connectNulls />
        {last && <ReferenceDot x={last.date} y={last.value!} r={3} fill={color} stroke="none" />}
      </LineChart>
    </ResponsiveContainer>
    {!last && <span className={chart.empty}>No readings in this range</span>}
  </>;
});

/// Evenly distribute ~6 X-axis ticks across the visible window so
/// dense series don't drown the axis in dates.
function evenTicks(visible: Array<{ date: string }>): string[] {
  const target = 6;
  if (visible.length <= target) return visible.map((p) => p.date);
  const step = (visible.length - 1) / (target - 1);
  const ticks: string[] = [];
  for (let i = 0; i < target; i++) {
    const idx = Math.round(i * step);
    ticks.push(visible[Math.min(idx, visible.length - 1)].date);
  }
  return ticks;
}

function formatTick(date: string, spanDays: number): string {
  if (spanDays > 90) return date.slice(0, 7); // YYYY-MM
  return date.slice(5); // MM-DD
}

export function reading(value: number, unit: string): string {
  if (unit === "hr") {
    const minutes = Math.round(value * 60);
    return Math.floor(minutes / 60) + "h " + minutes % 60 + "m";
  }
  return Math.round(value * 10) / 10 + (unit === "%" ? "%" : " " + unit);
}
