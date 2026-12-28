"use client";

import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { localIsoDate, shiftIsoDate } from "@/lib/iso-date";
import { ModalOverlay } from "./diary/ModalOverlay";
import { MonthGrid, MONTHS, daysInMonth } from "./MonthGrid";
import styles from "./DateField.module.css";

export function isIsoDay(value: string) {
  return /^\d{4}-\d{2}-\d{2}$/.test(value) && Number.isFinite(Date.parse(value)) && shiftIsoDate(value, 0) === value;
}

type Props = {
  label: string;
  calendar: string;
  value: string;
  onChange: (value: string) => void;
  inline?: boolean;
  autoFocus?: boolean;
  min?: string;
  max?: string;
};

export function DateField({ label, calendar, value, onChange, inline, autoFocus,
  min = "0001-01-01", max = "9999-12-31" }: Props) {
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [page, setPage] = useState<Element | null>(null);
  const valid = isIsoDay(value) && value >= min && value <= max;
  function show() {
    // WebKit does not focus buttons on click. Give ModalOverlay a reliable
    // return target when a second dialog opens inside Transfers or Trends.
    trigger.current?.focus();
    // A card that is a container would keep a fixed calendar inside it. In a
    // dialog the calendar stays, so that dialog knows it isn't on top.
    setPage(trigger.current?.closest("[data-modal-panel]") ? null : document.querySelector("[data-nutriterm]"));
    setOpen(true);
  }
  const popup = open && <Calendar label={label} date={value} min={min} max={max}
    onClose={() => setOpen(false)}
    onChoose={day => {
      if (day !== value) onChange(day);
      setOpen(false);
    }} />;
  return <>
    <div className={styles.field} data-inline={inline || undefined}>
      <label htmlFor={id}>{label}</label>
      <div className={styles.control}>
        <input type="text" id={id} value={value} autoFocus={autoFocus} autoComplete="off"
          required spellCheck={false} aria-invalid={!valid} placeholder="YYYY-MM-DD"
          maxLength={10} pattern="[0-9]{4}-[0-9]{2}-[0-9]{2}"
          onChange={event => onChange(event.currentTarget.value)}
          onKeyDown={event => {
            if (event.key === "ArrowDown" && event.altKey) {
              event.preventDefault();
              show();
            }
          }} />
        <button ref={trigger} type="button" aria-label={"Open " + calendar + " calendar"}
          aria-haspopup="dialog" aria-expanded={open} onClick={show}>
          <svg aria-hidden="true" viewBox="0 0 16 16" width="15" height="15" stroke="currentColor" fill="none">
            <rect x="1.5" y="2.5" width="13" height="12" rx="2" />
            <path d="M1.5 6h13M5 1v3M11 1v3M5 9h2m2 0h2m-6 3h2" />
          </svg>
        </button>
      </div>
    </div>
    {page ? createPortal(popup, page) : popup}
  </>;
}

function Calendar({ label, date, min, max, onChoose, onClose }: {
  label: string; date: string; min: string; max: string;
  onClose: () => void; onChoose: (date: string) => void;
}) {
  const days = useRef<HTMLDivElement>(null);
  const focusDay = useRef(true);
  const today = localIsoDate(new Date());
  const clamp = (s: string) => s < min ? min : s > max ? max : s;
  const [active, setActive] = useState(() => clamp(isIsoDay(date) ? date : today));
  const d = new Date(active + "T00:00:00Z");
  const year = d.getUTCFullYear();
  const month = d.getUTCMonth();
  const monthName = MONTHS[month] + " " + year;

  useLayoutEffect(() => {
    if (focusDay.current) {
      days.current?.querySelector<HTMLButtonElement>('button[tabindex="0"]')?.focus();
      focusDay.current = false;
    }
  }, [active]);

  function step(months: number) {
    const next = new Date(d);
    next.setUTCMonth(month + months, 1);
    if (next.getUTCFullYear() > 9999) return max;
    if (next.getUTCFullYear() < 1) return min;
    next.setUTCDate(Math.min(d.getUTCDate(), daysInMonth(next.getUTCFullYear(), next.getUTCMonth())));
    return clamp(next.toISOString().slice(0, 10));
  }

  function key(event: KeyboardEvent<HTMLButtonElement>) {
    const weekday = (d.getUTCDay() + 6) % 7;
    const shifts: Record<string, number> = {
      ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7, Home: -weekday, End: 6 - weekday,
    };
    let next;
    if (event.key === "PageUp" || event.key === "PageDown") {
      next = step((event.key === "PageUp" ? -1 : 1) * (event.shiftKey ? 12 : 1));
    } else if (Object.hasOwn(shifts, event.key)) {
      const delta = shifts[event.key];
      const target = d.getTime() + delta * 86400000;
      next = target >= Date.parse(max) ? max : target <= Date.parse(min) ? min : shiftIsoDate(active, delta);
    } else return;
    event.preventDefault();
    focusDay.current = next !== active;
    setActive(next);
  }

  function arrow(months: number, text: string, name: string) {
    const next = step(months);
    return <button type="button" aria-label={name}
      disabled={next.slice(0,7) === active.slice(0,7)}
      onClick={() => setActive(next)}>{text}</button>;
  }

  return <ModalOverlay label={label + " calendar"} className={styles.calendar} bare onClose={onClose}>
    <div className={styles.prompt}>Choose date · {label}</div>
    <div className={styles.nav}>
      {arrow(-12, "«", "Previous year")}
      {arrow(-1, "‹", "Previous month")}
      <strong aria-live="polite">{monthName}</strong>
      {arrow(1, "›", "Next month")}
      {arrow(12, "»", "Next year")}
    </div>
    <div className={styles.days} ref={days}>
      <MonthGrid year={year} month={month} date={date} today={today} onChoose={onChoose}
        cursor={{ active, min, max, onKeyDown: key }} />
    </div>
    <div className={styles.actions}>
      <button type="button" onClick={onClose}>Cancel</button>
      <button type="button" disabled={today < min || today > max} onClick={() => onChoose(today)}>Today</button>
    </div>
  </ModalOverlay>;
}
