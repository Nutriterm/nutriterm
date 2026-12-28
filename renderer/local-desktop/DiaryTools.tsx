import { useContext, useEffect, useId, useState, useTransition, type ReactNode } from "react";
import { RowSelection } from "@/app/app/diary/RowSelection";
import { changedElsewhere, errorMessage } from "@/app/app/diary/action-result";
import { limitError } from "@/app/app/diary/limits";
import { ActivityCheck, ActivityError, activityHeading, ActivityForm, ActivityName, ActivityNumber } from "@/app/app/diary/ActivityFields";
import { DialogButton, DialogFrame } from "@/app/app/DialogFrame";
import { LIMITS, readNumber } from "@/lib/numbers";
import { useWhenRead } from "@/lib/unsaved";
import { setClipboard } from "./clipboard";
import { createPortal } from "react-dom";
import { kcalFromMet } from "@/lib/activities";
import type { ActivityEntry } from "@/lib/db/diary";
import type { DiaryDaySnapshot } from "@/lib/db/diary-day-snapshot";
import { local } from "./diary";
import { openSync, useRouter } from "./router";
import { usePhone } from "@/app/app/usePhone";
import { Kitchen } from "./Kitchen";
import { Transfers } from "./Transfers";
import styles from "./DiaryTools.module.css";

function Icon({ d }: { d: string }) {
  return <svg aria-hidden="true" width="15" height="15" viewBox="0 0 24 24" fill="none"
    stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round">
    <path d={d} />
  </svg>;
}

export function DiaryTools({ date, snapshot }: { date: string; snapshot: DiaryDaySnapshot }) {
  const [modal, setModal] = useState<"library" | "transfer" | null>(null);
  const [undo, setUndo] = useState<string | null>(null);
  const [redo, setRedo] = useState<string | null>(null);
  const selection = useContext(RowSelection);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const phone = usePhone();
  const router = useRouter();
  useEffect(() => {
    let stale = false;
    local<{label: string | null; redoLabel: string | null}>("transferUndoStatus").then(
      ({ label, redoLabel }) => { if (!stale) { setUndo(label); setRedo(redoLabel); } },
      () => { if (!stale) { setUndo(null); setRedo(null); } },
    );
    return () => { stale = true; };
  }, [snapshot, modal]);
  async function revert(direction: "Undo" | "Redo") {
    if (busy || !(direction === "Undo" ? undo : redo)) return;
    setBusy(true);
    setError("");
    try {
      await local("transfer" + direction);
      setClipboard(null);
      setUndo(null);
      setRedo(null);
      router.refresh();
    } catch (e) {
      setError(errorMessage(e));
      router.refresh();
    } finally { setBusy(false); }
  }
  useEffect(() => {
    function shortcut(event: KeyboardEvent) {
      const key = event.key.toLowerCase();
      if ((!event.metaKey && !event.ctrlKey) || (key !== "z" && (key !== "y" || event.shiftKey)) ||
        event.altKey || event.repeat || event.isComposing || event.defaultPrevented ||
        document.querySelector('dialog[open], [role="dialog"], [data-diary-calendar]') ||
        (event.target instanceof Element && event.target.closest("input, textarea, select, [contenteditable]"))) return;
      event.preventDefault();
      void revert(key === "y" || event.shiftKey ? "Redo" : "Undo");
    }
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  });
  const Panel = modal === "library" ? Kitchen : Transfers;
  return <>
    <button className={styles.tool} type="button" data-library="" onClick={() => setModal("library")}>
      <Icon d="M4 4v16M8 4v16m4-16v16m3-16 5 15" />Library
    </button>
    <button className={styles.tool} type="button" onClick={() => setModal("transfer")}>
      <Icon d="M3 7h17m-5-5 5 5-5 5M21 17H4m5-5-5 5 5 5" />Transfer
    </button>
    {selection && <button type="button" aria-pressed={selection.active} className={styles.tool}
      title="Select rows · Ctrl or ⌘ + click · Shift for a range" onClick={selection.toggle}>
      <Icon d="M4 4h16v16H4zM8 12l3 3 6-7" />{phone ? "Select Rows" : "Select"}
    </button>}
    {phone && <>
      <button className={styles.tool} type="button"
        onClick={() => document.querySelector<HTMLElement>("[data-new-meal]")?.click()}>
        <Icon d="M2 11h20c-1 6-5 9-10 9s-9-3-10-9Zm14-7h6m-3-3v6" />New Meal
      </button>
      <button className={styles.tool} type="button"
        onClick={() => document.querySelector("[data-journal]")?.scrollIntoView()}>
        <Icon d="m15 5 4 4M4 16 17 3a2.83 2.83 0 0 1 4 4L8 20l-5 1z" />Journal
      </button>
      <button className={styles.tool} type="button" onClick={openSync}>
        <Icon d="M3 11a9 9 0 0 1 15.5-5L21 9m0-6v6h-6m6 4a9 9 0 0 1-15.5 5L3 15m0 6v-6h6" />
        {window.nutritermWeb ? "Sync Settings" : "Sync & Backups"}
      </button>
    </>}
    <button className={styles.tool} type="button" data-half="" data-stay="" disabled={!undo || busy} onClick={() => revert("Undo")}
      aria-keyshortcuts="Control+Z Meta+Z" title={undo ? "Undo · " + undo : "No changes to undo"}>
      <Icon d="M9 4 3 10l6 6M3 10h11a6 6 0 0 1 0 12h-2" />Undo
    </button>
    <button className={styles.tool} type="button" data-half="" data-stay="" disabled={!redo || busy} onClick={() => revert("Redo")}
      aria-keyshortcuts="Control+Shift+Z Meta+Shift+Z Control+Y" title={redo ? "Redo · " + redo : "No changes to redo"}>
      <Icon d="m15 4 6 6-6 6m6-6H10a6 6 0 0 0 0 12h2" />Redo
    </button>
    {error && <button type="button" className={styles.error} data-stay="" onClick={() => setError("")}>
      <span role="alert">{error}</span> ×
    </button>}
    {modal && <Panel date={date} revision={snapshot.revision} onClose={() => setModal(null)} onChanged={router.refresh} />}
  </>;
}

type Activity = ActivityEntry & { met?: number | null };

export function EditActivity({ activity, weightKg, children }: {
  activity: Activity; weightKg: number | null; children: ReactNode;
}) {
  const [editing, setEditing] = useState<Activity>();
  const [pending, startTransition] = useTransition();
  const router = useRouter();
  const edit = useWhenRead(() => setEditing(activity), pending);
  const close = () => setEditing(undefined);
  return <>
    <button type="button" className={styles.edit} aria-label={"Edit activity " + activity.name} onClick={() => edit()}>
      {children}<Icon d="m15 5 4 4M4 16 17 3a2.83 2.83 0 0 1 4 4L8 20l-5 1z" />
    </button>
    {editing && createPortal(
      <ActivityEditor activity={editing} weightKg={weightKg} close={close} saved={() => {
        close();
        startTransition(router.refresh);
      }} />,
      document.querySelector(".desktop-shell") ?? document.body,
    )}
  </>;
}

function ActivityEditor({ activity, weightKg, close, saved }: {
  activity: Activity; weightKg: number | null; close: () => void; saved: () => void;
}) {
  const form = useId();
  const [name, setName] = useState(activity.name);
  const [minutes, setMinutes] = useState(String(activity.duration_minutes ?? ""));
  // Preserve an imported duration outside the calculator range during
  // unrelated edits. A new duration must fit within one day.
  const sameMinutes = minutes === String(activity.duration_minutes);
  const [energy, setEnergy] = useState(String(activity.kcal));
  const [included, setIncluded] = useState(activity.included);
  const [replace, setReplace] = useState(false);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  return <DialogFrame title="Edit Activity" icon={activityHeading} size="narrow" busy={saving} onClose={close} footer={<>
    <DialogButton look="quiet" disabled={saving} onClick={close}>Cancel</DialogButton>
    <DialogButton look="primary" icon="check" type="submit" form={form} disabled={!name.trim() || saving}>
      {saving ? "Saving…" : "Save activity"}
    </DialogButton>
  </>}>
    <ActivityForm id={form} onSubmit={async event => {
      event.preventDefault();
      if (saving) return;
      const invalid = limitError("Activity name", name, activity.name);
      if (invalid) return setError(invalid);
      setError("");
      setSaving(true);
      try {
        await local("updateActivity", {
          date: activity.date, id: activity.id, name, kcal: readNumber(energy), included,
          duration_minutes: minutes ? readNumber(minutes) : null, ...(!replace && { previous: activity }),
        });
        saved();
      } catch (e) {
        if (changedElsewhere(e)) setReplace(true);
        setError(errorMessage(e));
        setSaving(false);
      }
    }}>
      <ActivityName autoFocus value={name} onChange={e => setName(e.target.value)} />
      {activity.duration_minutes !== null && <ActivityNumber label="Duration" unit="min" aria-label="Duration (minutes)"
        min={sameMinutes ? undefined : 1} max={sameMinutes ? undefined : 1440} value={minutes} onChange={e => {
          setMinutes(e.target.value);
          if (activity.met && e.target.validity.valid) {
            setEnergy(String(kcalFromMet(activity.met, weightKg, readNumber(e.target.value))));
          }
        }} />}
      <ActivityNumber label="Energy" unit="kcal" aria-label="Energy (kcal)" min={0} max={LIMITS.activityKcal[1]}
        value={energy} onChange={e => setEnergy(e.target.value)} />
      <ActivityCheck checked={included} onChange={e => setIncluded(e.target.checked)}>Count toward calorie budget</ActivityCheck>
      <ActivityError>{error}</ActivityError>
    </ActivityForm>
  </DialogFrame>;
}
