"use client";

import { createContext, useContext, useId, useRef, useState, useTransition } from "react";
import { useRouter } from "next/navigation";
import { attempt, useSaveOnce, useWhenRead } from "@/lib/unsaved";
import { changedElsewhere, errorMessage } from "./action-result";
import { ModalOverlay } from "./ModalOverlay";
import styles from "./MealTime.module.css";

// Only clients that persist a time per day and meal provide this action.
type Writer = (date: string, meal: string, time: string | null, from: { seen?: string | null }) => Promise<unknown>;
export const MealTimeWriter = createContext<Writer | null>(null);

export function MealTime({ date, meal, time }: { date: string; meal: string; time?: string | null }) {
  const write = useContext(MealTimeWriter);
  const router = useRouter();
  // Capture once per opening. Pre-filling every segment also sets AM/PM.
  const [initial, setInitial] = useState<string | null>(null);
  const [suggested, setSuggested] = useState(false);
  // The time may change elsewhere while this is open.
  const [opened, setOpened] = useState<string | null>(null);
  const [replace, setReplace] = useState(false);
  const [changed, setChanged] = useState(false);
  const close = () => setInitial(null);
  const [error, setError] = useState("");
  const [pending, startTransition] = useTransition();
  const field = useRef<HTMLInputElement>(null);
  const titleId = useId();
  const edit = useWhenRead(() => {
    setError("");
    setSuggested(!time);
    setOpened(time ?? null);
    setReplace(false);
    setChanged(false);
    setInitial(time ?? new Date().toTimeString().slice(0, 5));
  }, pending);
  // Leaving the page saves a time that was set, never the suggested one.
  const submit = useSaveOnce(initial !== null && changed,
    () => save(field.current?.value ?? ""), () => field.current);
  if (!write) return null;

  async function save(value: string | null) {
    if (pending) return false;
    if (value === opened && !replace) {
      close();
      return true;
    }
    return attempt(startTransition, async () => {
      try {
        await write!(date, meal, value, replace ? {} : { seen: opened });
      } catch (err) {
        if (changedElsewhere(err)) setReplace(true);
        setError(errorMessage(err));
        return false;
      }
      close();
      return true;
    }, router.refresh);
  }

  const label = time ? `Change time for ${meal}, ${time}` : `Set time for ${meal}`;
  return (
    <>
      <button type="button" className={styles.time} aria-label={label} title={label} onClick={() => edit()}>
        <svg aria-hidden="true" width="14" height="14" viewBox="0 0 24 24"
          fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round">
          <circle cx="12" cy="12" r="9" />
          <path d="M12 7v5l3 2" />
        </svg>
        {time ? <time dateTime={time}>{time}</time> : <span>Set time</span>}
      </button>
      {initial !== null && (
        <ModalOverlay labelledBy={titleId} className="w-full max-w-sm"
          onClose={pending ? undefined : close}>
          <h2 id={titleId} className="text-lg font-bold break-words">Time for {meal}</h2>
          <p className="text-sm text-text-dim">{date}</p>
          <form onSubmit={event => {
            event.preventDefault();
            void submit();
          }}>
            <div className="flex items-center gap-3 my-5">
              <input ref={field} aria-label="Meal time" type="time" required autoFocus
                defaultValue={initial} disabled={pending}
                style={suggested ? { color: "var(--text-dim)" } : undefined}
                onChange={() => { setSuggested(false); setChanged(true); setError(""); }}
                onKeyDown={event => {
                  if (event.key === "Enter" && !event.nativeEvent.isComposing) {
                    event.preventDefault();
                    event.currentTarget.form?.requestSubmit();
                  }
                }}
                className="rounded-md border border-border bg-background px-3 py-2 min-w-0 flex-1 text-lg font-mono" />
              <button type="button" disabled={pending} className="text-sm text-accent hover:underline"
                onClick={() => {
                  if (field.current) field.current.value = new Date().toTimeString().slice(0, 5);
                  setSuggested(false);
                  setChanged(true);
                  setError("");
                }}>Now</button>
            </div>
            {error && <p role="alert" className="mb-3 text-sm text-red-400">{error}</p>}
            <div className="flex items-center justify-end gap-3 flex-wrap text-sm">
              {time && <button type="button" className="mr-auto text-text-dim hover:text-accent"
                disabled={pending} onClick={() => void save(null)}>Clear time</button>}
              <button type="button" disabled={pending} onClick={close}
                className="rounded-md border border-border px-3 py-1.5">Cancel</button>
              <button type="submit" disabled={pending}
                className="rounded-md bg-accent text-background font-semibold px-3 py-1.5">
                {pending ? "Saving…" : "Save time"}
              </button>
            </div>
          </form>
        </ModalOverlay>
      )}
    </>
  );
}
