"use client";

import { useEffect, useId, useRef, useState, type CSSProperties } from "react";
import { filterMetrics, type MetricKey } from "@/lib/trends/metrics";
import { domain, reading, type Series } from "@/lib/trends/series";
import { metricColor } from "./chartTheme";
import { TracePlot, type PlotSelection } from "./TracePlot";
import type { ChartStyle } from "./ChartOptions";
import common from "./Chart.module.css";
import styles from "./Traces.module.css";

const icons: Record<string, string> = {
  "1008": "M12 2c2 6-1 7 3 10 2-1 2-3 2-4 5 5 4 14-5 14S2 13 8 8c0 2 1 3 1 3 3-3 3-6 3-9Z M12 15c-4 4-2 7 0 7 3 0 4-4 0-7Z",
  "1003": "M7 6 4 9m13 9 3-3M2 6l4-4m-3 6L1 6m7-3L6 1m16 17-4 4m3-6 2 2m-7 3 2 2M6 10l4-4M14 18l4-4M8 8l8 8",
  water: "M12 2C10 6 5 11 5 15a7 7 0 1 0 14 0c0-4-5-9-7-13ZM8.5 15q0 3 3 3.5",
  weight: "M5 3h14q2 0 2 2v14q0 2-2 2H5q-2 0-2-2V5q0-2 2-2ZM7 8q5-4 10 0l-2 4H9ZM12 11l2-3",
  "1079": "M21 3C18 5 6 2 5 13q0 6 6 6c9 0 10-9 10-16ZM3 22l12-12M9 16l-1-4m1 4 5-1",
  "1089": "M12 2 3 7v10l9 5 9-5V7ZM3 7l9 5 9-5M12 12v10",
  sleep: "M20 15A9 9 0 0 1 9 4a9 9 0 1 0 11 11Z",
};

export function Glyph({ path }: { path: string }) {
  return <svg aria-hidden="true" width="17" height="17" viewBox="0 0 24 24" fill="none"
    stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round">
    <path d={path} />
  </svg>;
}

export function MetricIcon({ series }: { series: Series }) {
  const { nutrientId, key } = series.metric;
  return <Glyph path={icons[nutrientId ?? key] ?? "M3 3v17h18M6 14l5-5 4 4 6-8"} />;
}

export function ink(slot: number) {
  // The phone palette uses sky for the water trace and amber for fiber.
  // Keep the order of the other themes' chart palettes.
  const color = slot === 2 ? "var(--third-trace, var(--chart-3))"
    : slot === 4 ? "var(--fifth-trace, var(--chart-5))" : "var(--chart-" + (slot + 1) + ")";
  return { "--ink": color } as CSSProperties;
}

type PickerProps = {
  series: Series;
  picks: MetricKey[];
  onPick: (key: MetricKey) => void;
};

export function MetricPicker({ series, picks, onPick, row }: PickerProps & { row?: number }) {
  const [open, setOpen] = useState(false);
  const [above, setAbove] = useState(false);
  const [query, setQuery] = useState("");
  const menuId = useId();
  const wrap = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      if (!wrap.current?.contains(event.target as Node)) setOpen(false);
    };
    window.addEventListener("pointerdown", outside);
    return () => window.removeEventListener("pointerdown", outside);
  }, [open]);

  function close() {
    setOpen(false);
    trigger.current?.focus({ preventScroll: true });
  }
  function toggle() {
    if (open) return close();
    const rect = trigger.current!.getBoundingClientRect();
    setAbove(rect.top > window.innerHeight - rect.bottom);
    setQuery("");
    setOpen(true);
  }
  const options = open ? filterMetrics(query) : [];
  const label = series.label + " (" + series.unit + ")";
  return <div className={styles.choose} ref={wrap}
    onBlur={event => {
      // WebKit can blur the search field with no relatedTarget when a
      // result is tapped. The document pointer handler covers outside taps.
      if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) setOpen(false);
    }}
    onKeyDown={event => {
      if (!open) return;
      // Global chart shortcuts must not pan or leave Focus while choosing.
      event.stopPropagation();
      if (event.nativeEvent.isComposing) return;
      if (event.key === "Escape") {
        event.preventDefault();
        close();
      } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const items = Array.from(event.currentTarget.querySelectorAll<HTMLElement>("input, button[aria-pressed]"));
        const index = items.indexOf(event.target as HTMLElement);
        const step = event.key === "ArrowDown" ? 1 : -1;
        items[(index + step + items.length) % items.length]?.focus();
      } else if (event.key === "Enter" && event.target instanceof HTMLInputElement && options.length > 0) {
        event.preventDefault();
        onPick(options[0].key);
        close();
      }
    }}>
    <button ref={trigger} type="button" aria-expanded={open} aria-controls={open ? menuId : undefined}
      aria-label={row === undefined ? label : "Change metric for row " + (row + 1) + ", " + label}
      className={styles.name} onClick={toggle}>
      <MetricIcon series={series} />
      <span title={series.metric.label}>{series.label}</span>
      <Glyph path="m6 9 6 6 6-6" />
    </button>
    {open && <div id={menuId} role="group" aria-label="Choose a metric" data-above={above}
      className={common.picker + " " + styles.menu}>
      <input autoFocus type="search" aria-label="Search metric" placeholder="Search metric…"
        value={query} onChange={e => setQuery(e.target.value)} />
      {options.length === 0 && <p role="status">No match.</p>}
      {options.map(m => {
        const current = m.key === series.metric.key;
        const other = picks.indexOf(m.key);
        const swap = !current && other >= 0 ? "Swap with row " + (other + 1) : undefined;
        return <button key={m.key} type="button" aria-pressed={current} title={swap}
          onClick={() => { onPick(m.key); close(); }}>
          <span aria-hidden="true" className={common.swatch}
            style={other >= 0 ? { ...ink(other), backgroundColor: "var(--ink)" } : { backgroundColor: metricColor(m) }} />
          {m.label} ({m.key === "water" ? "L" : m.unit})
          {swap && <small aria-hidden="true">Swap {other + 1}</small>}
        </button>;
      })}
    </div>}
  </div>;
}

type Props = PickerProps & {
  slot: number;
  dates: string[];
  cursor: number;
  dots: boolean;
  style?: ChartStyle;
  focus: boolean;
  onFocus: () => void;
  onSeek: (index: number) => void;
  selection?: PlotSelection;
};

export function TrendsChartCard({ series, picks, slot, dates, cursor, dots, style, focus, onFocus, onSeek, onPick, selection }: Props) {
  const v = series.values[cursor];
  const [lo, hi] = domain(series, focus, style?.zero);
  return <section className={styles.card} style={ink(slot)} aria-label={series.label}>
    <div className={styles.head}>
      <MetricPicker series={series} picks={picks} onPick={onPick} />
      <span className={styles.number}>{reading(v)} <small>{v === null ? "No log" : series.unit}</small></span>
      <button type="button" data-expand={slot} className={styles.expand}
        onClick={onFocus} aria-label={focus ? "Close Focus" : "Focus on " + series.label}
        title={focus ? "Back to all charts (Escape)" : "Focus on " + series.label}>
        <Glyph path={focus ? "M20 10h-6V4m0 6 6-6M4 14h6v6m0-6-6 6" : "M14 4h6v6m0-6-6 6M10 20H4v-6m0 6 6-6"} />
      </button>
    </div>
    <div className={styles.legends}>
      {focus ? <span className={styles.key}><i /> Daily <i /> 7d avg {reading(series.means[cursor])}</span>
        : <span title="Average of recorded days">Avg {reading(series.average)} {series.unit}</span>}
      {(series.budgets || series.goals.length > 0) && <ul aria-label={series.label + " reference lines"}>
        {series.budgets && <li title={series.estimated
          ? "Estimated from your current profile and each day’s logs"
          : "Recorded on each day in this diary. Gaps mean no budget was saved."}>
          <i style={{ color: "var(--accent)" }} />
          {series.estimated ? "Est. budget" : "Budget"} {reading(series.budgets[cursor])}
        </li>}
        {series.goals.map(g => <li key={g.label} title={g.label + " " + reading(g.value) + " " + series.unit}>
          {g.value >= lo && g.value <= hi && <i style={{ color: g.color }} />}
          {g.label} {reading(g.value)}
        </li>)}
      </ul>}
    </div>
    <TracePlot series={series} dates={dates} cursor={cursor} onSeek={onSeek} selection={selection}
      mode={focus ? "focus" : "trace"} style={style} dots={style ? style.fill === "Dots" : dots && !focus} />
  </section>;
}
