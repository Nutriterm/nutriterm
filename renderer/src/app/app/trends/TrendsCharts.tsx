"use client";

import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { HISTORY_DAYS, type TrendDay } from "@/lib/trends/history";
import { findMetric, WEB_DEFAULT_PICKS, type MetricKey } from "@/lib/trends/metrics";
import { dayLabel, reading, trendSeries, type TrendReferences } from "@/lib/trends/series";
import { Glyph, ink, MetricPicker, TrendsChartCard } from "./TrendsChartCard";
import { TracePlot, type Brush } from "./TracePlot";
import type { DateWindow } from "./DateWindow";
import { usePhone } from "../usePhone";
import styles from "./Traces.module.css";
import { ChartOptions, cycle, defaultChart, loadChart, styleKey, type ChartStyle } from "./ChartOptions";

type Props = {
  rows: TrendDay[];
  visibleWindowDays: number;
  offset: number;
  onPan: (days: number) => void;
  focus: number | null;
  setFocus: (slot: number | null) => void;
  ranges: ReactNode;
  selection?: {
    active: boolean;
    loading: boolean;
    choose: (next: DateWindow) => void;
    undo: () => void;
  };
  calorieBudget?: number;
  waterTarget?: number;
  references?: TrendReferences;
  /** Nutrients the rows hold. Without it they hold every one. */
  nutrients?: string[];
  onPicks?: (picks: MetricKey[]) => void;
};

const metricKey = (i: number) => "nutriterm.trends.chart." + i + ".metric";
const offsetKey = "nutriterm.trends.endOffsetDays";
const dotsKey = "nutriterm.trends.dots";

function read(key: string) {
  try { return localStorage.getItem(key); } catch { return null; }
}
const savedPicks = () => WEB_DEFAULT_PICKS.map((fallback, i) =>
  findMetric(read(metricKey(i)) as MetricKey)?.key ?? fallback);
export const nutrientsOf = (picks: MetricKey[]) => picks.flatMap(key => findMetric(key)?.nutrientId ?? []);
/** The desktop reads only what its charts show. */
export const chartNutrients = () => nutrientsOf(savedPicks());

function save(key: string, value: string) {
  try { localStorage.setItem(key, value); } catch { /* Browsing without storage is still supported. */ }
}

// Only one date window now. Use the first chart's position for users who
// panned before upgrading, leaving the old per-chart keys untouched.
function initialOffset(range: number, first: MetricKey) {
  const saved = read(offsetKey) ?? read("nutriterm.trends.chart.0.endOffsetDays");
  if (saved !== null) return Number.isInteger(+saved) ? Math.min(HISTORY_DAYS - range, Math.max(0, +saved)) : 0;
  const index = Number(read("nutriterm.trends.chart.0.endIndex"));
  if (!first.startsWith("nutrient:") || !Number.isInteger(index) || index < range) return 0;
  return Math.max(0, Math.max(365, Math.min(range * 3, HISTORY_DAYS)) - index);
}

export function TrendsCharts({ rows, visibleWindowDays, offset, onPan, focus, setFocus, ranges, selection, calorieBudget, waterTarget, references, nutrients, onPicks }: Props) {
  const [wanted, setWanted] = useState(() => nutrients ? savedPicks() : WEB_DEFAULT_PICKS);
  // The charts stay as they are until a newly chosen nutrient has been read.
  const [picks, setPicks] = useState(wanted);
  if (picks !== wanted && (!nutrients || nutrientsOf(wanted).every(id => nutrients.includes(id)))) setPicks(wanted);
  const phone = usePhone();
  const [dots, setDots] = useState(false);
  const [drawing, setDrawing] = useState({ overview: defaultChart, focus: defaultChart });
  const [activePlot, setActivePlot] = useState(0);
  const view = focus === null ? "overview" : "focus";
  const style = selection ? drawing[view] : undefined;
  function changeStyle(next: ChartStyle) {
    setDrawing(current => ({ ...current, [view]: next }));
    save(styleKey(focus !== null), JSON.stringify(next));
  }
  const [initialRange] = useState(visibleWindowDays);
  const [restoreOffset] = useState(!selection?.active);
  const [brush, setBrush] = useState<Brush | null>(null);
  const [daysBack, setDaysBack] = useState(0);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const saved = savedPicks();
    // eslint-disable-next-line react-hooks/set-state-in-effect -- hydrate saved choices after SSR
    setWanted(saved);
    setDots(read(dotsKey) === "true");
    setDrawing({
      overview: loadChart(read(styleKey(false)), read(dotsKey) === "true"),
      focus: loadChart(read(styleKey(true)), false),
    });
    if (restoreOffset) onPan(initialOffset(initialRange, saved[0]));
  }, [initialRange, onPan, restoreOffset]);

  const width = Math.min(visibleWindowDays, rows.length);
  const maxOffset = HISTORY_DAYS - visibleWindowDays;
  const endOffset = Math.min(offset, rows.length - width, maxOffset);
  const start = rows.length - endOffset - width;
  const cursor = Math.max(0, width - 1 - daysBack);
  const dates = useMemo(() => rows.slice(start, start + width).map(row => row.date), [rows, start, width]);
  const series = useMemo(() => picks.map(key =>
    trendSeries(rows, start, width, findMetric(key)!, calorieBudget, waterTarget, references)
  ), [rows, start, width, picks, calorieBudget, waterTarget, references]);

  function pan(days: number, back = 0) {
    const bounded = Math.min(maxOffset, Math.max(0, days));
    setDaysBack(back);
    onPan(bounded);
    if (!selection?.active) save(offsetKey, String(bounded));
  }
  function seek(index: number) {
    if (index < 0 && endOffset < maxOffset) pan(endOffset + 1, width - 1);
    else if (index >= width && endOffset > 0) pan(endOffset - 1);
    else setDaysBack(Math.max(0, Math.min(width - 1, width - 1 - index)));
  }
  function toggle(slot: number) {
    setFocus(focus === null ? slot : null);
    requestAnimationFrame(() => root.current?.querySelector<HTMLButtonElement>('[data-expand="' + slot + '"]')?.focus());
  }
  function pick(slot: number, key: MetricKey) {
    if (wanted[slot] === key) return;
    // Choosing an existing trace exchanges its position with this one.
    // Keep the active slot and cursor, including when editing another row.
    const other = wanted.indexOf(key);
    const next = wanted.slice();
    if (other >= 0) {
      next[other] = wanted[slot];
      save(metricKey(other), next[other]);
    }
    next[slot] = key;
    save(metricKey(slot), key);
    setWanted(next);
    onPicks?.(next);
  }

  useEffect(() => {
    function navigate(event: KeyboardEvent) {
      if (event.defaultPrevented || event.altKey || event.metaKey || event.ctrlKey ||
          document.querySelector("dialog[open], [aria-modal=true]") ||
          (event.target instanceof Element && event.target.closest("input,textarea,select,[contenteditable=true]"))) return;
      const slider = event.target instanceof Element && event.target.closest('[role="slider"]');
      if (brush) {
        if (event.key === "Escape") { setBrush(null); event.preventDefault(); }
        return;
      }
      if (style && ["f", "c", "y"].includes(event.key.toLowerCase())) {
        changeStyle(cycle(style, event.key.toLowerCase()));
      } else if (event.key === "Escape" && focus !== null) toggle(focus);
      else if (event.key === "ArrowLeft" || (slider && event.key === "ArrowDown")) seek(cursor - 1);
      else if (event.key === "ArrowRight" || (slider && event.key === "ArrowUp")) seek(cursor + 1);
      else if (slider && event.key === "Home") seek(0);
      else if (slider && event.key === "End") seek(width - 1);
      else if (event.key.toLowerCase() === "t") pan(0);
      else return;
      event.preventDefault();
    }
    window.addEventListener("keydown", navigate);
    return () => window.removeEventListener("keydown", navigate);
  });

  function card(slot: number) {
    return <TrendsChartCard key={slot} slot={slot} series={series[slot]} picks={picks} dates={dates}
      cursor={style?.guide === "Solo" && focus === null && slot !== activePlot ? width - 1 : cursor}
      style={style} dots={dots} focus={focus !== null} onFocus={() => toggle(slot)}
      onSeek={index => { setActivePlot(slot); seek(index); }} onPick={key => pick(slot, key)}
      selection={selection && !selection.loading ? {
        brush, setBrush, slot,
        apply: (first, last) => {
          setDaysBack(0);
          selection.choose({ days: last - first + 1, offset: endOffset + width - 1 - last });
        },
      } : undefined} />;
  }
  const date = dates[cursor];
  const showYear = width >= 365 || dates[0].slice(0, 4) !== dates[width - 1].slice(0, 4);
  const actions = <>
    {selection?.active && <button type="button" className={styles.back} title="Restore previous date range"
      aria-label="Undo date selection" onClick={() => { setDaysBack(0); selection.undo(); }}>
      <Glyph path="M9 4 3 10l6 6M3 10h11a6 6 0 0 1 0 12h-2" />Undo
    </button>}
    {style && <ChartOptions value={style} focus={focus !== null} change={changeStyle} />}
    {focus === null ? !style && <button type="button" className={styles.dots} aria-pressed={dots} aria-label="Dotted traces"
      onClick={() => { setDots(!dots); save(dotsKey, String(!dots)); }}>
      <svg width="24" height="13" viewBox="0 0 24 13" fill="none" strokeWidth="2" aria-hidden="true">
        <path d="M1 10 8 3 15 9 23 2" stroke="currentColor" strokeDasharray=".5 3.4" strokeLinecap="round" />
      </svg>Dots
    </button> : <button type="button" className={styles.back} onClick={() => toggle(focus)}>All charts</button>}
  </>;
  return <div className={styles.trends} ref={root}>
    <div className={styles.toolbar}>
      {phone ? <div data-page-heading=""><h1>Trends</h1>{actions}</div> : <h1>Trends</h1>}
      {ranges}
      {!phone && actions}
      <div className={styles.period}>
        <button type="button" aria-label="Earlier period" disabled={offset >= maxOffset}
          onClick={() => pan(endOffset + width)}><Glyph path="m15 5-7 7 7 7" /></button>
        <span>{dayLabel(dates[0], showYear)}{width > 1 && " – " + dayLabel(dates[width - 1], showYear)}</span>
        <b>{width}d</b>
        <button type="button" aria-label="Later period" disabled={!offset}
          onClick={() => pan(endOffset - width)}><Glyph path="m9 5 7 7-7 7" /></button>
      </div>
      <div className={styles.date}>
        <button type="button" aria-label="Previous day" disabled={!cursor && endOffset >= maxOffset}
          onClick={() => seek(cursor - 1)}><Glyph path="m15 5-7 7 7 7" /></button>
        <time dateTime={date}>{dayLabel(date, true)}</time>
        <button type="button" aria-label="Next day" disabled={cursor === width - 1 && !endOffset}
          onClick={() => seek(cursor + 1)}><Glyph path="m9 5 7 7-7 7" /></button>
        <button type="button" title="Show latest day (T)" onClick={() => pan(0)}>
          Latest <Glyph path="m8 3-5 5 5 5M3 8h10a6.5 6.5 0 1 1 0 13H9" />
        </button>
      </div>
    </div>
    {focus === null ? <div className={styles.traces}>
      {series.map((_, i) => card(i))}
      <div className={styles.sharedAxis} aria-hidden="true">
        {Array.from({ length: Math.min(width, 4) }, (_, i) => {
          const stamp = dates[Math.round(i * (width - 1) / Math.max(1, Math.min(width - 1, 3)))];
          return <span key={i}>{width > 365 ? stamp.slice(0, 7) : dayLabel(stamp)}</span>;
        })}
      </div>
    </div> :
      <div className={styles.focus}>
        {card(focus)}
        <div className={styles.table}>
          <div className={styles.row}>
            <span>Metric</span><span>{width} {width === 1 ? "day" : "days"}</span><span>Average</span><span>Low – high</span><span>{dayLabel(date)}</span>
          </div>
          {series.map((s, i) => <div key={i} className={styles.row} style={ink(i)} data-active={i === focus}>
            <MetricPicker row={i} series={s} picks={picks} onPick={key => pick(i, key)} />
            <button type="button" className={styles.selectRow} aria-pressed={i === focus} onClick={() => setFocus(i)}>
              <span className="sr-only">{s.label}</span>
              <TracePlot series={s} dates={dates} mode="mini" cursor={cursor} onSeek={seek} />
              <span>{reading(s.average)}</span>
              <span>{s.low === null ? "—" : reading(s.low) + " – " + reading(s.high)}</span>
              <span>{reading(s.values[cursor])} {s.unit}</span>
            </button>
          </div>)}
        </div>
      </div>}
  </div>;
}
