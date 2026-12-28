"use client";

import { useEffect, useState, useTransition } from "react";
import { useRouter } from "next/navigation";

import { captureEvent } from "@/lib/analytics/posthog-client";
import { shiftIsoDate } from "@/lib/iso-date";
import { HISTORY_DAYS, HISTORY_PAGE_DAYS, type TrendDay } from "@/lib/trends/history";
import { nutrientsOf, TrendsCharts } from "./TrendsCharts";
import type { TrendReferences } from "@/lib/trends/series";
import { DateWindowPicker, dateWindow, windowDates, type DateWindow } from "./DateWindow";
import { usePhone } from "../usePhone";
import styles from "./Traces.module.css";

const RANGES = [
  [7, "7 days"],
  [30, "30 days"],
  [90, "90 days"],
  [180, "180 days"],
  [365, "1 year"],
  [730, "2 years"],
  [1825, "5 years"],
  [3650, "10 years"],
] as const;

type Props = {
  initialDays: TrendDay[];
  view: string;
  customDates?: boolean;
  calorieBudget?: number;
  waterTarget?: number;
  references?: TrendReferences;
  /** The nutrients in `initialDays`, when they aren't all there. */
  nutrients?: string[];
};

function isPreviousPage(page: unknown, length: number, before: string): page is TrendDay[] {
  return Array.isArray(page) && page.length === length && page.every((row, index) =>
    row?.date === shiftIsoDate(before, index - length) &&
    row.values && typeof row.values === "object" && !Array.isArray(row.values) &&
    Object.values(row.values).every(Number.isFinite)
  );
}

export function TrendsZoomControls({ initialDays, view, calorieBudget, waterTarget, references, nutrients, customDates = false }: Props) {
  const router = useRouter();
  const [isPending, startTransition] = useTransition();
  const latest = initialDays[initialDays.length - 1].date;
  const [restored] = useState(() => {
    if (!customDates) return null;
    const params = new URLSearchParams(window.location.search);
    return dateWindow(params.get("from") ?? "", params.get("to") ?? "", latest);
  });
  const [visibleDays, setVisibleDays] = useState(restored?.days ?? initialDays.length);
  const [offset, setOffset] = useState(restored?.offset ?? 0);
  const [previous, setPrevious] = useState<DateWindow[]>(restored ? [{ days: initialDays.length, offset: 0 }] : []);
  const [picking, setPicking] = useState(false);
  const phone = usePhone();
  const [more, setMore] = useState(false);
  const custom = previous.length > 0;
  const [focus, setFocus] = useState<number | null>(null);

  // The page keys this component by account, scope, local day and URL
  // range. A refresh in the same view also invalidates older slices.
  const [history, setHistory] = useState({ source: initialDays, rows: initialDays, nutrients });
  const [failure, setFailure] = useState<{ query: string; refresh: boolean } | null>(null);
  if (history.source !== initialDays) {
    setHistory({ source: initialDays, rows: initialDays, nutrients });
    setFailure(null);
  }
  const { rows } = history;
  const loadedDays = rows.length;
  // Nutrients picked since. They are added to the days loaded so far.
  const [charts, setCharts] = useState<string[]>([]);
  const added = history.nutrients ? charts.filter(id => !history.nutrients!.includes(id)).join() : "";
  const before = added ? shiftIsoDate(latest, 1) : rows[0].date;
  const needed = Math.min(HISTORY_DAYS, visibleDays + offset + (focus === null ? 0 : 6));
  // All six metrics share one window. Focus also needs the six dates leading into it.
  const contextOnly = visibleDays + offset <= loadedDays && focus !== null;
  const gap = visibleDays > loadedDays ? visibleDays - loadedDays :
    contextOnly ? 6 : Math.max(90, visibleDays);
  // Desktop reads the contiguous missing slice from SQLite in one request,
  // including on a jump to a short interval several years ago.
  const chunk = added ? loadedDays : customDates ? needed - loadedDays :
    Math.min(HISTORY_PAGE_DAYS, gap, HISTORY_DAYS - loadedDays);
  const fullNavigation = !customDates && visibleDays > HISTORY_PAGE_DAYS && visibleDays > loadedDays;
  const ids = added || history.nutrients?.join();
  const query = !fullNavigation && !isPending && (added || needed > loadedDays)
    ? `/app/trends/history?offset=${added ? 0 : loadedDays}&days=${chunk}` + (ids === undefined ? "" : `&nutrients=${ids}`)
    : null;
  const failed = failure?.query === query;

  useEffect(() => {
    if (!query || failed) return;
    const controller = new AbortController();
    const { signal } = controller;
    async function loadEarlier(url: string) {
      try {
        const res = await fetch(url, {
          signal, cache: "no-store", credentials: "same-origin",
          headers: { "X-Trends-View": view },
        });
        if (signal.aborted) return;
        if (res.redirected || res.status === 401 || res.status === 409) {
          setFailure({ query: url, refresh: true });
          return;
        }
        if (!res.ok) throw new Error("History unavailable");
        const page: unknown = await res.json();
        if (!isPreviousPage(page, chunk, before)) throw new Error("Incomplete history");
        if (signal.aborted) return;
        setHistory((prev) => prev.source !== initialDays || prev.rows.length !== loadedDays ? prev
          : added ? {
            ...prev, nutrients: [...prev.nutrients!, ...added.split(",")],
            rows: prev.rows.map((row, i) => ({ ...row, values: { ...row.values, ...page[i].values } })),
          } : { ...prev, rows: [...page, ...prev.rows] });
      } catch {
        if (!signal.aborted) setFailure({ query: url, refresh: false });
      }
    }
    void loadEarlier(query);
    return () => controller.abort();
  }, [query, failed, initialDays, view, chunk, loadedDays, before, added]);

  // Refire trends_viewed when the user zooms (matches the original
  // per-range analytics, which only fired on full navigation).
  useEffect(() => {
    captureEvent("trends_viewed", { range_days: visibleDays });
  }, [visibleDays]);

  useEffect(() => {
    if (!customDates) return;
    const url = new URL(window.location.href);
    if (custom) {
      const dates = windowDates({ days: visibleDays, offset }, latest);
      url.searchParams.set("from", dates.from);
      url.searchParams.set("to", dates.to);
    } else {
      url.searchParams.delete("from");
      url.searchParams.delete("to");
    }
    if (url.href !== window.location.href) window.history.replaceState(window.history.state, "", url.href);
  }, [customDates, custom, visibleDays, offset, latest]);

  function choose(next: DateWindow) {
    if (next.days === visibleDays && next.offset === offset) return;
    setPrevious([...previous, { days: visibleDays, offset }]);
    setVisibleDays(next.days);
    setOffset(next.offset);
  }

  function undo() {
    const last = previous.at(-1);
    if (!last) return;
    setVisibleDays(last.days);
    setOffset(last.offset);
    setPrevious(previous.slice(0, -1));
  }

  function onZoomClick(target: number) {
    if (target === visibleDays && !custom) return;
    setPrevious([]);
    setVisibleDays(target);
    setOffset(custom ? 0 : Math.min(offset, HISTORY_DAYS - target));
    if (customDates || target <= loadedDays || target <= HISTORY_PAGE_DAYS) {
      // Smaller ranges reuse the chart data or just fill the gap.
      const url = new URL(window.location.href);
      url.searchParams.set("range", String(target));
      window.history.replaceState(window.history.state, "", url.toString());
    } else {
      // A multi-year jump is cheaper in a single page read than many
      // sequential requests. An explicit URL always loads its full range.
      startTransition(() => {
        router.push(`/app/trends?range=${target}`);
      });
    }
  }

  // A phone shows four, and the rest once asked.
  const rare = phone ? RANGES.filter(([value]) => value === 180 || value > 365) : [];
  const brief = (label: string) => label.replace(/ days/, "d").replace(/ years?/, "y");
  const range = ([value, label]: typeof RANGES[number]) => (
    <button key={value} type="button" aria-label={label} onClick={() => onZoomClick(value)}
      aria-pressed={!custom && visibleDays === value} disabled={isPending}>
      {value <= 90 ? <>{value}<span>days</span><b>d</b></> : brief(label)}
    </button>
  );
  const chosen = custom ? "Custom" : brief(rare.find(([value]) => value === visibleDays)?.[1] ?? "");
  const ranges = <div role="group" aria-label="Chart range" className={styles.range}>
    {RANGES.filter(r => !rare.includes(r)).map(range)}
    {phone && <button type="button" aria-expanded={more} aria-label={"More ranges" + (chosen && ", " + chosen)}
      data-chosen={!!chosen} onClick={() => setMore(!more)}>{!more && chosen || "More"}</button>}
    {(!phone || more) && rare.map(range)}
    {customDates && (!phone || more) && <button type="button" aria-pressed={custom} onClick={() => setPicking(true)}
      aria-label="Custom date range" title="Choose dates or drag across any chart">
      <svg aria-hidden="true" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round">
        <rect x="3" y="5" width="18" height="16" rx="3" /><path d="M7 3v4m10-4v4M3 10h18M8 15h3" />
      </svg>Custom
    </button>}
  </div>;

  const status = <div className="mb-4 text-sm empty:hidden">
    {failed ? (
      <div role="alert">
        {failure?.refresh ? (
          <>This view is out of date. <button type="button" className="underline" onClick={() => window.location.reload()}>Reload Trends</button></>
        ) : (
          <>Couldn’t load earlier dates. <button type="button" className="underline" onClick={() => setFailure(null)}>Retry</button></>
        )}
      </div>
    ) : (query && !added) || isPending ? (
      <div role="status">Loading earlier dates…</div>
    ) : null}
  </div>;

  return (
    <>
      {!phone && status}

      <TrendsCharts
        rows={rows}
        visibleWindowDays={visibleDays}
        offset={offset}
        onPan={setOffset}
        focus={focus}
        setFocus={setFocus}
        ranges={<>{phone && status}{ranges}</>}
        selection={customDates ? { active: custom, choose, undo, loading: visibleDays + offset > loadedDays } : undefined}
        calorieBudget={calorieBudget}
        waterTarget={waterTarget}
        references={references}
        nutrients={history.nutrients}
        onPicks={picks => setCharts(nutrientsOf(picks))}
      />
      {picking && <DateWindowPicker latest={latest} initial={{ days: visibleDays, offset }}
        onClose={() => setPicking(false)} onChoose={choose} />}
    </>
  );
}
