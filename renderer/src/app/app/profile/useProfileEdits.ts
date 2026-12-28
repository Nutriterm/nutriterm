import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { LIMITS, within } from "@/lib/numbers";
import { useUnsaved } from "@/lib/unsaved";
import { changedElsewhere } from "../diary/action-result";
import { updateProfile, type ProfileData } from "./actions";
import { localDiary } from "../installed/mode";

type Edits = Partial<ProfileData>;
type Feedback = { type: "success" | "error" | "failed"; message: string };

/** What is wrong with each part of the form, in the order it is asked for. */
export function profileErrors(form: ProfileData) {
  const percentages = [form.protein_pct, form.carbs_pct, form.fat_pct];
  const target = form.calorie_target;
  return {
    age: (!Number.isInteger(form.age) || !within(form.age, LIMITS.age)) &&
      "Enter your age in whole years, from 1 to 150.",
    height: !within(form.height_cm, LIMITS.heightCm) && "Enter a height from 40 to 300 cm.",
    extra: !within(form.additional_activity_kcal, LIMITS.extraActivity) &&
      "Additional activity must be between −10,000 and 30,000 kcal.",
    target: target != null && (!Number.isInteger(target) || !within(target, LIMITS.calorieTarget)) &&
      "Select Custom and enter a whole calorie target from 0 to 1,000,000 kcal.",
    split: (percentages.some(n => !Number.isInteger(n) || !within(n, LIMITS.macroPercent)) ||
      percentages.reduce((a, b) => a + b) !== 100) &&
      "Select Macros and enter whole percentages adding up to 100%.",
    rate: !within(form.weight_goal_kg_per_week, LIMITS.weeklyGoalKg) && "Enter a rate from −2 to +2 kg per week.",
  };
}

/** The first one that keeps the form from being saved. */
export function firstError(errors: Partial<ReturnType<typeof profileErrors>>) {
  return Object.values(errors).find(Boolean) || "";
}

export function useProfileEdits(initial: ProfileData, refresh: () => void, field: () => HTMLElement | null) {
  const [changes, setChanges] = useState<Edits>({});
  const [pending, setPending] = useState(false);
  const [feedback, setFeedback] = useState<Feedback | null>(null);
  // A refresh can fail or lag behind the next keystroke. Keep acknowledged
  // values visible until new props arrive, separately from unsaved edits.
  const [confirmed, setConfirmed] = useState({ source: initial, values: initial });
  const base = confirmed.source === initial ? confirmed.values : initial;
  // `seen` holds what each edited field showed before the edit.
  const current = useRef({ source: initial, base, edits: changes, seen: {} as Edits });
  const timer = useRef<number | undefined>(undefined);
  const writing = useRef<Promise<boolean> | null>(null);
  useLayoutEffect(() => {
    current.current.source = initial;
    current.current.base = base;
  }, [initial, base]);

  function edit<K extends keyof ProfileData>(key: K, value: ProfileData[K]) {
    const draft = current.current;
    const next = { ...draft.edits, [key]: value };
    if (!(key in draft.edits)) draft.seen = { ...draft.seen, [key]: draft.base[key] };
    // A revert while the previous value is being written is another edit.
    if (!writing.current && value === draft.base[key]) delete next[key];
    draft.edits = next;
    setChanges(next);
    setFeedback(null);
    if (localDiary) {
      clearTimeout(timer.current);
      timer.current = window.setTimeout(() => void flush(), 500);
    }
  }

  function discard() {
    clearTimeout(timer.current);
    current.current.edits = {};
    current.current.seen = {};
    setChanges({});
    setFeedback(null);
  }

  async function write() {
    const draft = current.current;
    const sent = draft.edits;
    const form = { ...draft.base, ...sent };
    const error = firstError(profileErrors(form));
    if (error) {
      setFeedback({ type: "error", message: error });
      return false;
    }
    setPending(true);
    try {
      const payload = localDiary ? { ...form, editedFields: Object.keys(sent), seen: draft.seen } : form;
      const result = await updateProfile(payload);
      if (!result.ok) {
        // Said once. Saving the same again replaces it.
        if (changedElsewhere(result)) draft.seen = {};
        setFeedback({ type: "failed", message: result.error });
        return false;
      }
      const remaining = { ...draft.edits };
      for (const key of Object.keys(sent) as (keyof ProfileData)[]) {
        if (remaining[key] === sent[key]) delete remaining[key];
      }
      draft.base = { ...draft.base, ...sent };
      draft.edits = remaining;
      draft.seen = Object.fromEntries(Object.keys(remaining).map(key => [key, draft.base[key as keyof ProfileData]]));
      setConfirmed({ source: draft.source, values: draft.base });
      setChanges(remaining);
      if (!Object.keys(remaining).length) setFeedback({ type: "success", message: "Profile saved." });
      refresh();
      return true;
    } catch {
      setFeedback({ type: "failed", message: "Couldn’t update your profile." });
      return false;
    } finally {
      setPending(false);
    }
  }

  async function flush(leaving = false): Promise<boolean> {
    clearTimeout(timer.current);
    // A second blur or route change can arrive while an older write is in
    // flight. Wait for it and only send fields that remain dirty.
    if (writing.current && !await writing.current) return false;
    if (!Object.keys(current.current.edits).length && localDiary) return true;
    if (!writing.current) writing.current = write().finally(() => { writing.current = null; });
    if (!await writing.current) return false;
    return leaving && Object.keys(current.current.edits).length ? flush(true) : true;
  }

  const dirty = Object.keys(changes).length > 0;
  const save = useUnsaved(localDiary && dirty, () => flush(true), field);
  const waiting = localDiary && dirty && !feedback;
  useEffect(() => {
    if (!waiting) return;
    const hidden = () => { if (document.hidden) void save(); };
    document.addEventListener("visibilitychange", hidden);
    return () => document.removeEventListener("visibilitychange", hidden);
  }, [waiting, save]);
  useEffect(() => () => clearTimeout(timer.current), []);

  useEffect(() => {
    if (feedback?.type !== "success") return;
    const id = window.setTimeout(() => setFeedback(null), 2400);
    return () => clearTimeout(id);
  }, [feedback]);

  return { form: { ...base, ...changes }, dirty, pending, feedback, setFeedback, edit, flush, discard };
}
