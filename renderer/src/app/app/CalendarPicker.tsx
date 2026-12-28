"use client";

import { useState, useRef, useEffect, useCallback } from "react";
import { useRouter } from "next/navigation";
import { SheetControls } from "./diary/SheetControls";
import { daysInMonth, MonthGrid, MONTHS } from "./MonthGrid";
import { usePhone } from "./usePhone";
import { localIsoDate as fmt, shiftIsoDate } from "@/lib/iso-date";
import styles from "./CalendarPicker.module.css";

type Props = {
  date: string; // YYYY-MM-DD
  basePath: string; // e.g. "/app/diary" or "/app/nutrients"
  /** When provided, day selections (prev/next buttons and calendar
   *  cells) call this instead of routing — used by the diary page's
   *  client-side day cache so a click is a local state change, not a
   *  full Server Component re-render. */
  onDateChange?: (date: string) => void;
  /** Background hint that the user is about to view a date soon (e.g.
   *  hovered the prev/next button). The caller can warm its cache so
   *  the actual click is instant. No-op when omitted. */
  onPrefetch?: (date: string) => void;
};

function parseDate(s: string): Date {
  return new Date(s + "T00:00:00");
}

export function formatPrimary(dateStr: string): string {
  const d = parseDate(dateStr);
  return d.toLocaleDateString("en-US", {
    weekday: "short",
    month: "short",
    day: "numeric",
  });
}

/**
 * Today/Yesterday/Tomorrow label. Takes a `today` argument rather
 * than calling `new Date()` directly because the server (UTC) and
 * client (user's local TZ) disagree at the day boundary — without
 * a single source of truth React fires a hydration mismatch when
 * the calendar bar would say "Yesterday" on the server and "Today"
 * on the client. Caller passes `null` during SSR and the post-mount
 * value once the client hydrates.
 */
function formatSecondary(dateStr: string, today: string | null): string {
  if (today === null) return "";
  // Civil-day arithmetic on YYYY-MM-DD strings via UTC midnight —
  // avoids the `getTime() ± 86_400_000` pattern, which works for the
  // current 00:00-anchored inputs but fails subtly if anyone later
  // calls this with a non-midnight Date.
  const yesterday = shiftIsoDate(today, -1);
  const tomorrow = shiftIsoDate(today, 1);
  if (dateStr === today) return "Today";
  if (dateStr === yesterday) return "Yesterday";
  if (dateStr === tomorrow) return "Tomorrow";
  const d = parseDate(dateStr);
  return d.getFullYear().toString();
}

type View = "month" | "month_picker" | "year_picker";

export function CalendarPicker({
  date,
  basePath,
  onDateChange,
  onPrefetch,
}: Props) {
  const router = useRouter();
  const phone = usePhone();
  const [open, setOpen] = useState(false);
  const [view, setView] = useState<View>("month");
  const ref = useRef<HTMLDivElement>(null);
  const popupRef = useRef<HTMLDivElement>(null);

  const current = parseDate(date);
  const [viewYear, setViewYear] = useState(current.getFullYear());
  const [viewMonth, setViewMonth] = useState(current.getMonth());
  const [entryDates, setEntryDates] = useState<Set<string>>(new Set());
  // `today` is null during SSR + first client render so the markup
  // matches; populated post-mount with the user's local-TZ today.
  // Without this the Today/Yesterday label flips between server
  // (UTC) and client (local) at the day boundary and React reports
  // a hydration mismatch.
  const [today, setToday] = useState<string | null>(null);
  useEffect(() => {
    const update = () => setToday(fmt(new Date()));
    update();
    const timer = window.setInterval(update, 60000);
    window.addEventListener("focus", update);
    document.addEventListener("visibilitychange", update);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", update);
      document.removeEventListener("visibilitychange", update);
    };
  }, []);

  // Reset view when date prop changes
  useEffect(() => {
    const d = parseDate(date);
    setViewYear(d.getFullYear());
    setViewMonth(d.getMonth());
  }, [date]);

  // Fetch dates with entries for the viewed month
  useEffect(() => {
    if (!open) return;
    const from = `${viewYear}-${String(viewMonth + 1).padStart(2, "0")}-01`;
    const lastDay = daysInMonth(viewYear, viewMonth);
    const to = `${viewYear}-${String(viewMonth + 1).padStart(2, "0")}-${String(lastDay).padStart(2, "0")}`;

    const controller = new AbortController();
    fetch(`/api/diary/dates?from=${from}&to=${to}`, {
      signal: controller.signal,
    })
      .then((r) => r.json())
      .then((data: { dates?: string[] }) => {
        if (data.dates) setEntryDates(new Set(data.dates));
      })
      .catch(() => {
        // Ignore errors; markers just won't show.
      });
    return () => controller.abort();
  }, [open, viewYear, viewMonth]);

  // Close on click outside
  useEffect(() => {
    if (!open) return;
    function handler(e: MouseEvent) {
      if (ref.current && !ref.current.contains(e.target as Node)) {
        setOpen(false);
        setView("month");
      }
    }
    document.addEventListener("mousedown", handler);
    return () => document.removeEventListener("mousedown", handler);
  }, [open]);

  const prevMonth = useCallback(() => {
    if (viewMonth === 0) {
      setViewYear((y) => y - 1);
      setViewMonth(11);
    } else {
      setViewMonth((m) => m - 1);
    }
  }, [viewMonth]);

  const nextMonth = useCallback(() => {
    if (viewMonth === 11) {
      setViewYear((y) => y + 1);
      setViewMonth(0);
    } else {
      setViewMonth((m) => m + 1);
    }
  }, [viewMonth]);

  // Non-passive wheel listener so we can preventDefault to stop page scroll.
  // React's onWheel is passive by default and can't call preventDefault.
  useEffect(() => {
    if (!open) return;
    const node = popupRef.current;
    if (!node) return;
    let lastWheel = 0;
    function onWheel(e: WheelEvent) {
      e.preventDefault();
      // Debounce to ~150ms per tick (trackpads fire many events)
      const now = Date.now();
      if (now - lastWheel < 120) return;
      lastWheel = now;
      if (view !== "month") return;
      if (e.deltaY > 0) nextMonth();
      else if (e.deltaY < 0) prevMonth();
    }
    node.addEventListener("wheel", onWheel, { passive: false });
    return () => node.removeEventListener("wheel", onWheel);
  }, [open, view, prevMonth, nextMonth]);

  // Keyboard support: arrow keys when open
  useEffect(() => {
    if (!open) return;
    function handler(e: KeyboardEvent) {
      if (view !== "month") return;
      if (e.key === "ArrowLeft") {
        e.preventDefault();
        prevMonth();
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        nextMonth();
      } else if (e.key === "Escape") {
        setOpen(false);
      } else if (e.key === "t" || e.key === "T") {
        goToday();
      }
    }
    document.addEventListener("keydown", handler);
    return () => document.removeEventListener("keydown", handler);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, view, prevMonth, nextMonth]);

  function close() {
    setOpen(false);
    setView("month");
  }

  function navigate(day: string) {
    close();
    if (onDateChange) {
      onDateChange(day);
    } else {
      router.push(`${basePath}?date=${day}`);
    }
  }

  function maybePrefetch(day: string) {
    if (onPrefetch) onPrefetch(day);
  }

  function goToday() {
    navigate(fmt(new Date()));
  }

  function shiftDay(delta: number) {
    const d = parseDate(date);
    d.setDate(d.getDate() + delta);
    navigate(fmt(d));
  }

  function selectMonth(m: number) {
    setViewMonth(m);
    setView("month");
  }

  function selectYear(y: number) {
    setViewYear(y);
    setView("month");
  }

  // false on server + first client render, becomes accurate after the
  // mount-time effect fires.
  const isToday = today !== null && date === today;
  const secondary = formatSecondary(date, today);
  const thisYear = !/^\d/.test(secondary) || secondary === today?.slice(0, 4);

  return (
    <div ref={ref} className="relative inline-flex">
      {/* Day navigation */}
      <div className={`inline-flex items-stretch ${styles.days}`}>
        <button
          type="button"
          onClick={() => shiftDay(-1)}
          onMouseEnter={() => maybePrefetch(shiftIsoDate(date, -1))}
          onFocus={() => maybePrefetch(shiftIsoDate(date, -1))}
          className="px-3 hover:bg-surface hover:text-accent text-text-dim transition flex items-center text-lg leading-none"
          aria-label="Previous day"
        >
          ‹
        </button>
        <button
          type="button"
          onClick={() => setOpen((o) => !o)}
          className={`px-2.5 gap-2 rounded-md hover:bg-surface transition flex items-center justify-center h-8 border border-border ${styles.date}`}
          aria-haspopup={phone ? "dialog" : undefined}
        >
          <svg aria-hidden="true" viewBox="0 0 16 16" width="14" height="14" stroke="currentColor" fill="none">
            <rect x="1.5" y="2.5" width="13" height="12" rx="2" />
            <path d="M1.5 6h13M5 1v3M11 1v3M5 9h2m2 0h2m-6 3h2" />
          </svg>
          <span className="text-sm leading-tight">
            {formatPrimary(date)}
          </span>
          <span
            className={phone && thisYear ? "sr-only" : `text-xs ${
              isToday ? "text-accent" : "text-text-dim"
            }`}
          >
            {secondary}
          </span>
        </button>
        <button
          type="button"
          onClick={() => shiftDay(1)}
          onMouseEnter={() => maybePrefetch(shiftIsoDate(date, 1))}
          onFocus={() => maybePrefetch(shiftIsoDate(date, 1))}
          className="px-3 hover:bg-surface hover:text-accent text-text-dim transition flex items-center text-lg leading-none"
          aria-label="Next day"
        >
          ›
        </button>
      </div>

      {/* Calendar dropdown */}
      {phone && open && <div className={styles.backdrop} onClick={close} />}
      {open && (
        <div
          ref={popupRef}
          data-diary-calendar=""
          className={`absolute top-full mt-2 right-0 z-50 rounded-xl border border-border bg-surface shadow-lg p-4 w-[280px] max-w-[calc(100vw-20px)] ${styles.popup}`}
          {...(phone && { role: "dialog", "aria-label": "Choose date" })}
        >
          {phone && <div className={styles.title} aria-hidden="true">Choose Date</div>}
          {phone && <SheetControls onClose={close} />}
          {view === "month" && (
            <>
              {/* Month/year nav */}
              <div className={`flex items-center justify-between mb-3 ${styles.nav}`}>
                <button
                  type="button"
                  onClick={prevMonth}
                  className="px-2 py-0.5 rounded border border-border hover:bg-surface-light text-xs font-mono"
                  title="Previous month (← key)"
                >
                  {phone ? "‹" : "←"}
                </button>
                <div className="flex items-center gap-1 text-sm font-semibold">
                  <button
                    type="button"
                    onClick={() => setView("month_picker")}
                    className="px-2 py-0.5 rounded hover:bg-surface-light hover:text-accent transition"
                    title="Pick month"
                  >
                    {MONTHS[viewMonth]}
                  </button>
                  <button
                    type="button"
                    onClick={() => setView("year_picker")}
                    className="px-2 py-0.5 rounded hover:bg-surface-light hover:text-accent transition"
                    title="Pick year"
                  >
                    {viewYear}
                  </button>
                </div>
                <button
                  type="button"
                  onClick={nextMonth}
                  className="px-2 py-0.5 rounded border border-border hover:bg-surface-light text-xs font-mono"
                  title="Next month (→ key)"
                >
                  {phone ? "›" : "→"}
                </button>
              </div>

              <MonthGrid year={viewYear} month={viewMonth} date={date} today={today}
                entries={entryDates} onChoose={navigate} />

              {/* Today button */}
              <div className={`mt-3 text-right ${styles.today}`}>
                <button
                  type="button"
                  onClick={goToday}
                  className="text-xs text-accent hover:underline"
                >
                  Today
                </button>
              </div>
            </>
          )}

          {view === "month_picker" && (
            <>
              <div className={`flex items-center justify-between mb-3 ${styles.nav}`}>
                <button
                  type="button"
                  onClick={() => setView("month")}
                  className="text-xs text-text-dim hover:text-accent"
                >
                  ← Back
                </button>
                <span className="text-sm font-semibold">Pick month</span>
                <span />
              </div>
              <div className="grid grid-cols-3 gap-1">
                {MONTHS.map((m, i) => (
                  <button
                    key={m}
                    type="button"
                    onClick={() => selectMonth(i)}
                    className={`py-2 rounded text-xs font-mono transition ${
                      i === viewMonth
                        ? "bg-accent text-background font-semibold"
                        : "text-foreground hover:bg-surface-light"
                    }`}
                  >
                    {m.slice(0, 3)}
                  </button>
                ))}
              </div>
            </>
          )}

          {view === "year_picker" && (
            <>
              <div className={`flex items-center justify-between mb-3 ${styles.nav}`}>
                <button
                  type="button"
                  onClick={() => setView("month")}
                  className="text-xs text-text-dim hover:text-accent"
                >
                  ← Back
                </button>
                <span className="text-sm font-semibold">Pick year</span>
                <span />
              </div>
              <YearPicker selectedYear={viewYear} onSelect={selectYear} />
            </>
          )}
        </div>
      )}
    </div>
  );
}

function YearPicker({
  selectedYear,
  onSelect,
}: {
  selectedYear: number;
  onSelect: (y: number) => void;
}) {
  const [centerYear, setCenterYear] = useState(selectedYear);
  const ref = useRef<HTMLDivElement>(null);
  const years: number[] = [];
  for (let y = centerYear - 6; y <= centerYear + 5; y++) years.push(y);

  useEffect(() => {
    const node = ref.current;
    if (!node) return;
    let last = 0;
    function onWheel(e: WheelEvent) {
      e.preventDefault();
      const now = Date.now();
      if (now - last < 120) return;
      last = now;
      setCenterYear((c) => (e.deltaY > 0 ? c + 1 : c - 1));
    }
    node.addEventListener("wheel", onWheel, { passive: false });
    return () => node.removeEventListener("wheel", onWheel);
  }, []);

  return (
    <div ref={ref}>
      <div className={`flex items-center justify-between mb-2 ${styles.nav}`}>
        <button
          type="button"
          onClick={() => setCenterYear((c) => c - 12)}
          className="px-2 py-0.5 rounded border border-border hover:bg-surface-light text-xs font-mono"
        >
          ←
        </button>
        <span className="text-xs text-text-dim font-mono">
          {years[0]} – {years[years.length - 1]}
        </span>
        <button
          type="button"
          onClick={() => setCenterYear((c) => c + 12)}
          className="px-2 py-0.5 rounded border border-border hover:bg-surface-light text-xs font-mono"
        >
          →
        </button>
      </div>
      <div className="grid grid-cols-3 gap-1">
        {years.map((y) => (
          <button
            key={y}
            type="button"
            onClick={() => onSelect(y)}
            className={`py-2 rounded text-xs font-mono transition ${
              y === selectedYear
                ? "bg-accent text-background font-semibold"
                : "text-foreground hover:bg-surface-light"
            }`}
          >
            {y}
          </button>
        ))}
      </div>
    </div>
  );
}
