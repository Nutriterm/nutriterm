"use client";

import Link from "next/link";
import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import { formatShortDate } from "@/lib/format";
import { localIsoDate, shiftIsoDate } from "@/lib/iso-date";
import { HISTORY_DAYS } from "@/lib/trends/history";
import { dayLabel } from "@/lib/trends/series";
import { DateField } from "../DateField";
import { DiaryIcon } from "../diary/DiaryIcon";
import { ModalOverlay } from "../diary/ModalOverlay";
import { SheetTitle } from "../diary/SheetControls";
import { dateWindow, windowDates, windowProblem, type DateWindow } from "../trends/DateWindow";
import type { Brush } from "../trends/TracePlot";
import { touchOnly, usePhone } from "../usePhone";
import { ProfileTrendChart, reading, type TrendSample } from "./ProfileTrendChart";
import { ProfileIcon } from "./ProfileIcon";
import profile from "./Profile.module.css";
import sheets from "./ProfileSheets.module.css";
import chart from "./Measurements.module.css";

const PERIODS = [
  [7, "7 days"],
  [30, "30 days"],
  [90, "90 days"],
  [180, "6 months"],
  [365, "1 year"],
  [730, "2 years"],
  [1825, "5 years"],
  [3650, "10 years"],
] as const;

const STORAGE_PERIOD_KEY = "nutriterm.profile.period";
const STORAGE_WINDOW_KEY = "nutriterm.profile.window";

type Props = {
  weight: TrendSample[];
  sleep: TrendSample[];
  bodyFat: TrendSample[];
  latestWeight?: TrendSample | null;
  latestBodyFat?: TrendSample | null;
  /** What a phone shows between the latest readings and the charts. */
  children?: ReactNode;
};

function caption({ days, offset }: DateWindow, latest: string) {
  const { from, to } = windowDates({ days, offset }, latest);
  if (days === 1) return dayLabel(to, true);
  return dayLabel(from, from.slice(0, 4) !== to.slice(0, 4)) + " – " + dayLabel(to, true) + " · " + days + " days";
}

// Reference the same calendar day across sparse series. The view only slices the
// loaded ten-year history. Moving a boundary never discards a measurement.
export function ProfileTrendsSection({ weight, sleep, bodyFat, latestWeight, latestBodyFat, children }: Props) {
  const phone = usePhone();
  const pickerId = useId();
  const traces = useRef<HTMLDivElement>(null);
  const latest = [weight, sleep, bodyFat].map(items => items.at(-1)?.date ?? "").sort().at(-1)
    || localIsoDate(new Date());
  const [period, setPeriod] = useState(90);
  const [windows, setWindows] = useState<DateWindow[]>([]);
  const [picking, setPicking] = useState(false);
  const range = useRef<HTMLSelectElement>(null);
  const [brush, setBrush] = useState<Brush | null>(null);
  const active = windows.at(-1);
  const current = active ?? { days: period, offset: 0 };
  const { days, offset } = current;
  const dates = useMemo(() => {
    const { from } = windowDates({ days, offset }, latest);
    return Array.from({ length: days }, (_, i) => shiftIsoDate(from, i));
  }, [latest, days, offset]);

  useEffect(() => {
    // Hydrate after the initial render to match the server. Retain absolute
    // selected dates if a new reading arrives while a range is open.
    try {
      const parsed = Number(localStorage.getItem(STORAGE_PERIOD_KEY));
      const [from, to] = (localStorage.getItem(STORAGE_WINDOW_KEY) ?? "").split("/");
      const restored = dateWindow(from, to, latest);
      /* eslint-disable react-hooks/set-state-in-effect -- hydrate local range preferences */
      if (PERIODS.some(([days]) => days === parsed)) setPeriod(parsed);
      setWindows(restored ? [restored] : []);
      setBrush(null);
      /* eslint-enable react-hooks/set-state-in-effect */
    } catch { /* Preferences are optional. */ }
  }, [latest]);

  const choosing = brush !== null;
  useEffect(() => {
    if (!choosing) return;
    const cancel = () => setBrush(null);
    const key = (event: KeyboardEvent) => {
      if (event.key === "Escape") { event.preventDefault(); cancel(); }
    };
    window.addEventListener("keydown", key);
    window.addEventListener("blur", cancel);
    return () => {
      window.removeEventListener("keydown", key);
      window.removeEventListener("blur", cancel);
    };
  }, [choosing]);

  function show(next: DateWindow[]) {
    setBrush(null);
    setPicking(false);
    setWindows(next);
    try {
      const selected = next.at(-1);
      if (selected) {
        const { from, to } = windowDates(selected, latest);
        localStorage.setItem(STORAGE_WINDOW_KEY, from + "/" + to);
      } else localStorage.removeItem(STORAGE_WINDOW_KEY);
    } catch { /* The current range still works without storage. */ }
  }
  function select(next: DateWindow) {
    if (next.days !== days || next.offset !== offset) show([...windows, next]);
  }
  function applyPeriod(next: number) {
    show([]);
    setPeriod(next);
    try { localStorage.setItem(STORAGE_PERIOD_KEY, String(next)); } catch { /* Session only. */ }
  }
  function closePicker(next = current) {
    select(next);
    setPicking(false);
    range.current?.focus();
  }
  function selection(first: number, last: number) {
    return { days: last - first + 1, offset: offset + days - 1 - last };
  }
  const preview = brush && brush.edge !== brush.anchor
    ? selection(Math.min(brush.anchor, brush.edge), Math.max(brush.anchor, brush.edge))
    : null;
  const linked = {
    dates, brush, setBrush,
    apply: (first: number, last: number) => select(selection(first, last)),
  };

  const periods = (
    <select ref={range} aria-label="Period" value={picking || active ? "custom" : period}
      onChange={event => {
        if (event.target.value === "custom") setPicking(true);
        else applyPeriod(Number(event.target.value));
      }}>
      {PERIODS.map(([days, label]) => <option key={days} value={days}>{label}</option>)}
      <option value="custom">Custom</option>
    </select>
  );
  const picker = <DatePicker latest={latest} initial={current} onChoose={closePicker} onClose={closePicker} />;
  const series = [
    { label: "Weight", unit: "kg", color: "var(--chart-5)", points: weight, latestPoint: latestWeight, icon: "weight" },
    { label: "Sleep", unit: "hr", color: "var(--chart-2)", points: sleep, latestPoint: undefined, icon: "dinner" },
    { label: "Body Fat", unit: "%", color: "var(--chart-4)", points: bodyFat, latestPoint: latestBodyFat, icon: "fat" },
  ] as const;

  function showChart(slot: number) {
    const card = traces.current?.children[slot];
    card?.scrollIntoView({ block: "center" });
    card?.querySelector("a")?.focus({ preventScroll: true });
  }

  const charts = (
    <section className={`${profile.card} ${chart.measurements}`} data-profile-measurements="">
      {!phone && <div className={chart.heading}>
        <h2 className={profile.title}><ProfileIcon name="measures" />Measurements</h2>
        {periods}
      </div>}

      <div className={chart.dates} role="group" aria-label="Measurement date range">
        <button type="button" aria-label="Previous measurement window" disabled={offset + days >= HISTORY_DAYS}
          onClick={() => select({ days, offset: Math.min(HISTORY_DAYS - days, offset + days) })}>‹</button>
        <output aria-live={preview ? "off" : "polite"} data-selecting={!!preview}>
          {caption(preview ?? current, latest)}
        </output>
        <button type="button" aria-label="Next measurement window" disabled={!offset}
          onClick={() => select({ days, offset: Math.max(0, offset - days) })}>›</button>
        {active && <>
          {!picking && <button type="button" aria-label="Choose dates" title="Choose dates"
            onClick={() => setPicking(true)}>
            <ProfileIcon name="calendar" size={16} />
          </button>}
          <button type="button" onClick={() => show(windows.slice(0, -1))}>Undo</button>
          <button type="button" onClick={() => show([])}>Reset</button>
        </>}
        {!phone && <Link href="/app/diary" className={profile.link}><ProfileIcon name="diary" size={15} />Log in Diary</Link>}
      </div>
      {picking && !phone && picker}

      <div className={chart.traces} ref={traces}>
        {series.map(({ icon, ...item }, slot) => (
          <ProfileTrendChart key={item.label} slotIndex={slot} icon={phone && <DiaryIcon name={icon} size={18} />}
            {...item} {...linked} />
        ))}
      </div>
    </section>
  );
  if (!phone) return charts;
  return <>
    <section>
      <div data-section-bar="">
        <h2>Measurements</h2>
        <span className={sheets.period}>{periods}<DiaryIcon name="down" size={13} /></span>
      </div>
      <div className={profile.card}>
        <div className={sheets.measures}>
          {series.map(({ label, unit, color, points, latestPoint }, slot) => {
            const last = latestPoint ?? points.at(-1);
            const text = last ? reading(last.value, unit) : "—";
            const name = text.match(/ ?(kg|%)$/)?.[0] ?? "";
            return (
              <button key={label} type="button" onClick={() => showChart(slot)}>
                <span style={{ color }}>{label}</span>
                <strong>{text.slice(0, text.length - name.length)}<small>{name}</small></strong>
                <Spark points={points} dates={dates} color={color} />
              </button>
            );
          })}
        </div>
        <Link href="/app/diary" className={sheets.link}>
          <DiaryIcon name="pencil" size={18} /><b>Log Measurements</b>
          <span>{formatShortDate(localIsoDate(new Date()))}</span><DiaryIcon name="right" size={14} />
        </Link>
      </div>
    </section>
    {children}
    <section>
      <div data-section-bar=""><h2>Measurement History</h2></div>
      {charts}
    </section>
    {picking && <ModalOverlay bare labelledBy={pickerId} onClose={() => closePicker()}>
      <SheetTitle id={pickerId} icon={<ProfileIcon name="calendar" />}>Custom Range</SheetTitle>
      <div data-sheet-body="">{picker}</div>
    </ModalOverlay>}
  </>;
}

/** The chart's line alone. */
function Spark({ points, dates, color }: { points: TrendSample[]; dates: string[]; color: string }) {
  const at = new Map(dates.map((date, i) => [date, i]));
  const seen = points.filter(point => at.has(point.date));
  const values = seen.map(point => point.value);
  const min = Math.min(...values), span = Math.max(...values) - min;
  const line = seen.map(({ date, value }) =>
    `${(at.get(date)! * 100 / Math.max(1, dates.length - 1)).toFixed(2)} ${(span ? 25 - 23 * (value - min) / span : 14).toFixed(2)}`);
  const [first, last] = [line[0], line.at(-1)].map(point => point?.split(" ")[0]);
  return (
    <svg aria-hidden="true" viewBox="0 0 100 32" preserveAspectRatio="none" style={{ color }}>
      {line.length > 0 && <>
        <path d={`M${line.join("L")}L${last} 32L${first} 32Z`} fill="currentColor" opacity=".13" />
        <path d={`M${line.join("L")}h0`} fill="none" stroke="currentColor" strokeWidth="1.6"
          strokeLinecap="round" strokeLinejoin="round" vectorEffect="non-scaling-stroke" />
      </>}
    </svg>
  );
}

function DatePicker({ initial, latest, onChoose, onClose }: {
  initial: DateWindow;
  latest: string;
  onChoose: (range: DateWindow) => void;
  onClose: () => void;
}) {
  const phone = usePhone();
  const start = windowDates(initial, latest);
  const [from, setFrom] = useState(start.from);
  const [to, setTo] = useState(start.to);
  const chosen = dateWindow(from, to, latest);
  const limits = { min: shiftIsoDate(latest, 1 - HISTORY_DAYS), max: latest };
  return (
    <form className={chart.picker}
      onSubmit={event => {
        event.preventDefault();
        if (chosen) onChoose(chosen);
      }}
      onKeyDown={event => {
        // A calendar open over the page has its own Escape.
        if (event.key !== "Escape" || !event.currentTarget.contains(event.target as Node)) return;
        event.preventDefault();
        onClose();
      }}>
      <DateField label="From" calendar="start" value={from} onChange={setFrom} autoFocus={!touchOnly()} {...limits} />
      <span aria-hidden="true">–</span>
      <DateField label="Through" calendar="end" value={to} onChange={setTo} {...limits} />
      <button type="submit" className={profile.save} data-sheet-action="main" disabled={!chosen}>Apply</button>
      <p role="status">{!chosen ? windowProblem(from, to, latest) : !phone ? "or drag on a chart"
        : chosen.days === 1 ? "1 day" : chosen.days + " days"}</p>
    </form>
  );
}
