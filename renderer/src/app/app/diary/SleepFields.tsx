"use client";

import { useId, useLayoutEffect, useRef, useState, useTransition } from "react";
import { useRouter } from "next/navigation";
import { numberHint, readNumber } from "@/lib/numbers";
import { attempt, useSaveOnce, useWhenRead } from "@/lib/unsaved";
import { localDiary } from "../installed/mode";
import type { From } from "../useSavedNumber";
import { alertIfFailed, changedElsewhere } from "./action-result";

type Part = "hours" | "minutes";

function fields(hours: number | null) {
  if (hours == null) return { h: "", m: "" };
  const minutes = Math.round(hours * 60);
  return { h: String(Math.floor(minutes / 60)), m: String(minutes % 60).padStart(2, "0") };
}

function readHours(h: string, m: string): number | string | null {
  if (!h && !m) return null;
  const whole = m ? Number(/^\d*$/.test(h) ? h : NaN) : readNumber(h);
  if (!/^\d*$/.test(m) || Number.isNaN(whole)) {
    return (!m && numberHint(h)) || "Enter hours and minutes, like 7:30 or 7.5.";
  }
  if (Number(m) > 59) return "Minutes must be between 0 and 59.";
  const hours = whole + Number(m) / 60;
  return hours >= 0 && hours <= 24 ? hours : "Sleep must be between 0 and 24 hours.";
}

export function SleepFields({ hours, onSave, onClear }: {
  hours: number | null;
  onSave: (hours: number, ...from: From[]) => Promise<unknown>;
  onClear: (...from: From[]) => Promise<unknown>;
}) {
  const router = useRouter();
  const [editing, setEditing] = useState<Part | null>(null);
  // What was opened. It may change elsewhere while someone types.
  const [opened, setOpened] = useState(hours);
  const [changed, setChanged] = useState(false);
  const [replace, setReplace] = useState(false);
  const [error, setError] = useState("");
  const [pending, startTransition] = useTransition();
  const display = useRef<HTMLButtonElement>(null);
  const hour = useRef<HTMLInputElement>(null);
  const minute = useRef<HTMLInputElement>(null);
  const returnFocus = useRef(false);
  const valueId = useId();
  const initial = fields(editing ? opened : hours);

  // A click opens the part it landed on. A keyboard activation starts
  // at hours, with minutes preserved until the user changes them.
  useLayoutEffect(() => {
    if (editing) {
      const field = editing === "hours" ? hour.current : minute.current;
      field?.focus();
      field?.select();
    } else if (returnFocus.current) {
      display.current?.focus();
      returnFocus.current = false;
    }
  }, [editing]);

  const save = useSaveOnce(editing !== null && changed, async () => {
    if (!hour.current || !minute.current) return true;
    const h = hour.current.value.trim();
    const m = minute.current.value.trim();
    const next = readHours(h, m);
    if (typeof next === "string") {
      setError(next);
      return false;
    }
    setError("");
    if ((h === initial.h && m === initial.m) || next === opened) {
      setEditing(null);
      return true;
    }
    const from = localDiary && !replace ? [{ seen: opened }] : [];
    return attempt(startTransition, async () => {
      const result = await (next === null ? onClear(...from) : onSave(next, ...from));
      if (alertIfFailed(result)) {
        if (changedElsewhere(result)) setReplace(true);
        setError("Unsaved");
        return false;
      }
      setEditing(null);
      return true;
    }, router.refresh);
  }, () => (Number(minute.current?.value) > 59 ? minute : hour).current);

  const edit = useWhenRead((part: Part) => {
    setOpened(hours);
    setChanged(false);
    setReplace(false);
    setEditing(part);
  }, pending);

  function finish(saving: boolean, focus: boolean) {
    if (pending) return;
    returnFocus.current = focus;
    if (saving) return void save();
    setError("");
    setEditing(null);
  }

  function go(field: HTMLInputElement | null, end = false) {
    field?.focus();
    if (end) field?.setSelectionRange(field.value.length, field.value.length);
    else field?.select();
  }

  function typeHours(event: React.FormEvent<HTMLInputElement>) {
    const field = event.currentTarget;
    const other = minute.current!;
    const text = field.value;
    // Accept a pasted time as well as typing through the two fields.
    const parts = /^(\d{1,2})[:h\s]\s*(\d{0,2})m?$/i.exec(text) ?? /^(\d{1,2})(\d{2})$/.exec(text);
    if (parts) {
      field.value = parts[1];
      if (parts[2]) other.value = parts[2];
      go(other);
    } else if (/[.,]/.test(text)) {
      other.value = "";
    } else if (/^(?:[3-9]|\d\d)$/.test(text) && !(event.nativeEvent as InputEvent).inputType?.startsWith("delete")) {
      go(other);
    }
  }

  function typeMinutes(event: React.FormEvent<HTMLInputElement>) {
    const field = event.currentTarget;
    const other = hour.current!;
    // The 7 in 7.5 has already advanced to the minutes. Move the
    // decimal point back to hours so the next digit lands after it.
    if (/^[.,]$/.test(field.value) && /^\d+$/.test(other.value)) {
      field.value = "";
      other.value += ".";
      go(other, true);
    } else if (/^\d{1,2}m$/i.test(field.value)) {
      field.value = field.value.slice(0, -1);
    }
  }

  function key(event: React.KeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing) return;
    const field = event.currentTarget;
    const inHours = field === hour.current;
    if (event.key === "Escape" || event.key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      finish(event.key === "Enter", true);
    } else if (inHours && event.key === "ArrowRight" && field.selectionEnd === field.value.length) {
      event.preventDefault();
      go(minute.current);
    } else if (!inHours && event.key === "ArrowLeft" && field.selectionStart === 0) {
      event.preventDefault();
      go(hour.current);
    } else if (!inHours && event.key === "Backspace" && !field.value) {
      event.preventDefault();
      go(hour.current, true);
    } else if (!inHours && /^[:h ]$/i.test(event.key)) {
      event.preventDefault();
    }
  }

  if (!editing) {
    return (
      <button
        ref={display}
        type="button"
        aria-label="Sleep: change"
        aria-describedby={valueId}
        title="Change sleep"
        className="whitespace-nowrap font-mono text-lg font-bold hover:text-accent"
        onClick={(event) => edit((event.target as HTMLElement).closest("[data-minutes]") ? "minutes" : "hours")}
      >
        <span id={valueId}>
          {hours == null ? <span className="text-text-dim">—</span> : (
            <>
              {(Number(initial.h) > 0 || initial.m === "00") &&
                <span>{initial.h}<small className="text-xs text-text-dim">h</small></span>}
              {initial.m !== "00" &&
                <span data-minutes=""> {Number(initial.m)}<small className="text-xs text-text-dim">m</small></span>}
            </>
          )}
        </span>
      </button>
    );
  }

  const input = "w-[2.4em] min-w-0 rounded border border-border bg-background text-center font-mono text-base font-bold focus:text-accent";
  return (
    <>
      <span
        role="group"
        aria-label="Sleep"
        data-unsaved=""
        className="inline-flex items-center gap-0.5 max-w-full"
        onInput={() => {
          setChanged(true);
          setError("");
        }}
        onMouseDown={(event) => {
          if (!(event.target instanceof HTMLInputElement)) event.preventDefault();
          else if (event.target !== document.activeElement) {
            event.preventDefault();
            go(event.target);
          }
        }}
        onBlur={(event) => {
          if (event.relatedTarget && event.currentTarget.contains(event.relatedTarget)) return;
          if (!event.currentTarget.closest("[inert]")) finish(true, false);
        }}
      >
        <input ref={hour} aria-label="Sleep, hours" inputMode="decimal" autoComplete="off" readOnly={pending}
          className={input} placeholder="h" defaultValue={initial.h} onInput={typeHours} onKeyDown={key} />
        <span className="text-text-dim" aria-hidden="true">:</span>
        <input ref={minute} aria-label="Sleep, minutes" inputMode="numeric" autoComplete="off" readOnly={pending}
          className={input} placeholder="m" defaultValue={initial.m} onInput={typeMinutes} onKeyDown={key} />
      </span>
      {error && <span role="alert" className="block text-xs text-red-400">{error}</span>}
      {error === "Unsaved" && <button type="button" className="text-xs text-accent" disabled={pending}
        onMouseDown={e => e.preventDefault()} onClick={() => finish(true, true)}>Retry</button>}
    </>
  );
}
