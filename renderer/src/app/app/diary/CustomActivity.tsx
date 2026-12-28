import { useEffect, useId, useRef, useTransition } from "react";
import { useRouter } from "next/navigation";
import { LIMITS, numberHint, readNumber, within } from "@/lib/numbers";
import { attempt, formClosed, useSaveOnce } from "@/lib/unsaved";
import { DialogButton, DialogView } from "../DialogFrame";
import { alertIfFailed } from "./action-result";
import { addActivity } from "./actions";
import { activityHeading, ActivityForm, ActivityName, ActivityNumber } from "./ActivityFields";
import { limitError } from "./limits";

export type ActivityDraft = { name: string; kcal: string };
export type OptimisticActivity = {
  id: string;
  date: string;
  name: string;
  kcal: number;
  included: boolean;
  activity_catalog_id: number | null;
  duration_minutes: number | null;
};

/** An activity that isn't in the catalog, or a number from a watch. */
export function CustomActivity({ date, draft, onDraft, onBack, onClose, onOptimisticAdd }: {
  date: string;
  draft: ActivityDraft;
  onDraft: (draft: ActivityDraft) => void;
  /** To the search it came from. */
  onBack?: () => void;
  onClose: () => void;
  onOptimisticAdd?: (row: OptimisticActivity) => void;
}) {
  const { name, kcal } = draft;
  const [isPending, startTransition] = useTransition();
  const router = useRouter();
  const form = useId();
  const nameRef = useRef<HTMLInputElement>(null);
  const kcalRef = useRef<HTMLInputElement>(null);

  // A walk added later is another one, even if this one was saved after all.
  useEffect(() => () => formClosed("activity"), []);

  const add = useSaveOnce(Boolean(name.trim() || kcal.trim()), async () => {
    const missing = !name.trim() ? nameRef : !kcal.trim() ? kcalRef : null;
    if (missing) {
      missing.current?.focus();
      return false;
    }
    const kcalNum = readNumber(kcal);
    const invalid = limitError("Activity name", name) || numberHint(kcal) ||
      (Number.isInteger(kcalNum) && within(kcalNum, LIMITS.activityKcal) ? "" : "Enter a whole number from 0 to 10,000,000 kcal.");
    if (alertIfFailed({ error: invalid })) return false;
    const trimmed = name.trim();
    return attempt(startTransition, async () => {
      if (onOptimisticAdd) {
        onOptimisticAdd({
          id: `optimistic-${Date.now()}`,
          date,
          name: trimmed,
          kcal: kcalNum,
          included: true,
          activity_catalog_id: null,
          duration_minutes: null,
        });
      }
      const result = await addActivity({
        date,
        name: trimmed,
        kcal: kcalNum,
        included: true,
      });
      // The refresh drops the optimistic row either way; a refused add
      // keeps the form so it can be retried.
      if (alertIfFailed(result)) {
        router.refresh();
        return false;
      }
      onDraft({ name: "", kcal: "" });
      onClose();
      return true;
    }, router.refresh);
  }, () => (!name.trim() || limitError("Activity name", name) ? nameRef : kcalRef).current);

  return (
    <DialogView title="Custom Activity" icon={activityHeading} onClose={onClose} footer={<>
      {onBack
        ? <DialogButton look="quiet" icon="back" onClick={onBack}>Back</DialogButton>
        : <DialogButton look="quiet" onClick={onClose}>Cancel</DialogButton>}
      <DialogButton look="primary" icon="check" type="submit" form={form} disabled={isPending}>
        {isPending ? "Saving…" : "Add to diary"}
      </DialogButton>
    </>}>
      <ActivityForm id={form} noValidate data-unsaved="" onSubmit={event => {
        event.preventDefault();
        void add();
      }}>
        <ActivityName ref={nameRef} autoFocus={!name} placeholder="Name your activity" value={name}
          onChange={event => onDraft({ name: event.target.value, kcal })} />
        <ActivityNumber ref={kcalRef} autoFocus={!!name} label="Energy" unit="kcal" aria-label="Energy (kcal)"
          min={0} max={LIMITS.activityKcal[1]} value={kcal}
          onChange={event => onDraft({ name, kcal: event.target.value })} />
      </ActivityForm>
    </DialogView>
  );
}
