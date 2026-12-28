"use client";

import { useState } from "react";
import { shiftIsoDate } from "@/lib/iso-date";
import { HISTORY_DAYS } from "@/lib/trends/history";
import { dayLabel } from "@/lib/trends/series";
import { ModalOverlay } from "../diary/ModalOverlay";
import { DateField, isIsoDay } from "../DateField";
import styles from "./Traces.module.css";

export type DateWindow = { days: number; offset: number };

// Dates are inclusive civil days. Local midnights can be 23 or 25 hours apart.
export function dateWindow(from: string, to: string, latest: string): DateWindow | null {
  if (!isIsoDay(from) || !isIsoDay(to) || from > to || to > latest || from < shiftIsoDate(latest, 1 - HISTORY_DAYS)) return null;
  const offset = (Date.parse(latest) - Date.parse(to)) / 86400000;
  return { days: 1 + (Date.parse(to) - Date.parse(from)) / 86400000, offset };
}

export function windowDates({ days, offset }: DateWindow, latest: string) {
  const to = shiftIsoDate(latest, -offset);
  return { from: shiftIsoDate(to, 1 - days), to };
}

/** Why `dateWindow` turned these dates down. */
export function windowProblem(from: string, to: string, latest: string) {
  if (!isIsoDay(from) || !isIsoDay(to)) return "Enter dates as YYYY-MM-DD or use the calendar.";
  if (to < from) return "Start date must be on or before the end date.";
  return "Choose dates between " + dayLabel(shiftIsoDate(latest, 1 - HISTORY_DAYS), true)
    + " and " + dayLabel(latest, true) + ".";
}

export function DateWindowPicker({ initial, latest, onChoose, onClose }: {
  initial: DateWindow;
  latest: string;
  onChoose: (next: DateWindow) => void;
  onClose: () => void;
}) {
  const earliest = shiftIsoDate(latest, 1 - HISTORY_DAYS);
  const [dates, setDates] = useState(() => windowDates(initial, latest));
  const { from, to } = dates;
  const range = dateWindow(from, to, latest);
  return <ModalOverlay labelledBy="trend-period" onClose={onClose} className={styles.windowDialog}>
    <form onSubmit={event => {
      event.preventDefault();
      if (range) { onChoose(range); onClose(); }
    }}>
      <h2 id="trend-period">Custom date range</h2>
      <div className={styles.fields}>
        <DateField label="Start date" calendar="start" autoFocus value={from} min={earliest} max={latest}
          onChange={value => setDates({ ...dates, from: value })} />
        <DateField label="End date" calendar="end" value={to} min={earliest} max={latest}
          onChange={value => setDates({ ...dates, to: value })} />
      </div>
      <p role="status">{range
        ? (range.days === 1 ? "1 day" : range.days + " days") + " · Drag across a chart to narrow the range."
        : windowProblem(from, to, latest)}</p>
      <footer>
        <button type="button" onClick={onClose}>Cancel</button>
        <button type="submit" disabled={!range}>Apply range</button>
      </footer>
    </form>
  </ModalOverlay>;
}
