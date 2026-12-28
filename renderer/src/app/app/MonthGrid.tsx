"use client";

import type { KeyboardEvent } from "react";

const DAYS = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
export const MONTHS = [
  "January", "February", "March", "April", "May", "June",
  "July", "August", "September", "October", "November", "December",
];

export function daysInMonth(year: number, month: number): number {
  const d = new Date(0);
  d.setUTCFullYear(year, month + 1, 0);
  return d.getUTCDate();
}

type Cursor = {
  active: string;
  min: string;
  max: string;
  onKeyDown: (event: KeyboardEvent<HTMLButtonElement>) => void;
};

/** Monday-first calendar shared by the diary switcher and date fields.
 * Keep the latter local so choosing a date never navigates or fetches a diary. */
export function MonthGrid({ year, month, date, today, entries, onChoose, cursor }: {
  year: number;
  month: number;
  date: string;
  today: string | null;
  entries?: Set<string>;
  onChoose: (value: string) => void;
  cursor?: Cursor;
}) {
  const prefix = String(year).padStart(4, "0") + "-" + String(month + 1).padStart(2, "0") + "-";
  const offset = (new Date(prefix + "01T00:00:00Z").getUTCDay() + 6) % 7;
  return <>
    <div className="grid grid-cols-7 gap-0 mb-1" aria-hidden="true">
      {DAYS.map(d => <div key={d} className="text-center text-xs font-mono text-text-dim py-1">{d}</div>)}
    </div>
    <div className="grid grid-cols-7 gap-0">
      {Array.from({ length: offset }, (_, i) => <div key={i} className="w-full aspect-square" />)}
      {Array.from({ length: daysInMonth(year, month) }, (_, i) => {
        const iso = prefix + String(i + 1).padStart(2, "0");
        const selected = iso === date;
        const color = selected ? "bg-accent text-background font-semibold"
          : iso === today ? "text-accent font-semibold hover:bg-surface-light"
            : "text-foreground hover:bg-surface-light";
        return <button key={iso} type="button"
          className={`w-full aspect-square flex flex-col items-center justify-center text-xs font-mono rounded-full transition relative ${color}`}
          onClick={() => onChoose(iso)}
          aria-current={iso === today ? "date" : undefined}
          aria-label={cursor && "Choose " + iso}
          aria-pressed={cursor && selected}
          tabIndex={cursor && (cursor.active === iso ? 0 : -1)}
          disabled={cursor && (iso < cursor.min || iso > cursor.max)}
          onKeyDown={cursor?.onKeyDown}>
          <span>{i + 1}</span>
          {entries?.has(iso) && !selected && <span className="absolute bottom-1 w-1 h-1 rounded-full bg-accent" />}
        </button>;
      })}
    </div>
  </>;
}
