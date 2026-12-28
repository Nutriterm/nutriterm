"use client";

import { useState, useTransition } from "react";
import { reportFood } from "./report-food-actions";
import {
  FOOD_REPORT_REASONS,
  type FoodReportReason,
} from "./report-food-types";

interface Props {
  /** USDA catalog id when reporting a public catalog food. */
  foodId?: number | null;
  /** custom_foods.id UUID when reporting a user-private custom. */
  foodRemoteId?: string | null;
  /** Display label for the food being reported (header text). */
  foodLabel: string;
  /** Closes the dialog without submitting. */
  onClose: () => void;
}

const REASON_LABELS: Record<FoodReportReason, string> = {
  wrong_calories: "Calories look wrong",
  wrong_macros: "Protein / carbs / fat look wrong",
  wrong_name: "Wrong name or brand",
  duplicate: "Duplicate of another food",
  other: "Something else",
};

/**
 * Two-step form rendered inside ModalOverlay (so it stacks cleanly
 * on top of the FoodSearchModal). Reason → optional comment → submit.
 * On success, swaps to a confirmation state that auto-dismisses
 * after a tap on Close — mostly so the user knows the report was
 * received and we don't accidentally double-submit.
 */
export function ReportFoodDialog({
  foodId,
  foodRemoteId,
  foodLabel,
  onClose,
}: Props) {
  const [reason, setReason] = useState<FoodReportReason>("wrong_calories");
  const [comment, setComment] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [submittedId, setSubmittedId] = useState<string | null>(null);
  const [pending, startTransition] = useTransition();

  function submit() {
    setError(null);
    startTransition(async () => {
      const res = await reportFood({
        food_id: foodId ?? null,
        food_remote_id: foodRemoteId ?? null,
        reason,
        comment,
      });
      if (!res.ok) {
        setError(res.error ?? "Couldn't submit the report. Try again later.");
        return;
      }
      setSubmittedId(res.report_id ?? "");
    });
  }

  if (submittedId !== null) {
    return (
      <div className="w-[420px]">
        <h2 className="text-lg font-bold mb-2">Thanks for the report.</h2>
        <p className="text-sm text-text-dim mb-4">
          We&rsquo;ll look at <strong className="text-foreground">{foodLabel}</strong>{" "}
          and apply a fix when we confirm the issue. You can keep
          using the food in the meantime.
        </p>
        <div className="flex justify-end">
          <button
            type="button"
            onClick={onClose}
            className="px-3 py-1.5 rounded-md bg-accent text-background text-sm font-medium hover:bg-accent/90"
          >
            Close
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="w-[420px]">
      <h2 className="text-lg font-bold mb-1">Report a problem</h2>
      <p className="text-xs text-text-dim mb-4 truncate" title={foodLabel}>
        {foodLabel}
      </p>

      <fieldset className="space-y-2 mb-4">
        <legend className="text-xs font-mono text-text-dim uppercase tracking-wider mb-2">
          What&rsquo;s wrong?
        </legend>
        {FOOD_REPORT_REASONS.map((r) => (
          <label
            key={r}
            className="flex items-center gap-2 text-sm cursor-pointer"
          >
            <input
              type="radio"
              name="report-reason"
              value={r}
              checked={reason === r}
              onChange={() => setReason(r)}
              disabled={pending}
              className="accent-accent"
            />
            <span>{REASON_LABELS[r]}</span>
          </label>
        ))}
      </fieldset>

      <label className="block text-xs font-mono text-text-dim uppercase tracking-wider mb-1">
        Detail (optional)
      </label>
      <textarea
        value={comment}
        onChange={(e) => setComment(e.target.value.slice(0, 1000))}
        rows={3}
        maxLength={1000}
        placeholder="What did you expect, what did you see?"
        disabled={pending}
        className="w-full rounded-md border border-border bg-surface/40 px-3 py-2 text-sm text-foreground placeholder:text-text-dim focus:outline-none focus:border-accent mb-2 resize-none"
      />
      <div className="text-xs text-text-dim text-right mb-4">
        {comment.length}/1000
      </div>

      {error && (
        <p className="text-xs text-danger mb-3" role="alert">
          {error}
        </p>
      )}

      <div className="flex justify-end gap-2">
        <button
          type="button"
          onClick={onClose}
          disabled={pending}
          className="px-3 py-1.5 rounded-md border border-border text-text-dim text-sm hover:text-foreground"
        >
          Cancel
        </button>
        <button
          type="button"
          onClick={submit}
          disabled={pending}
          className="px-3 py-1.5 rounded-md bg-accent text-background text-sm font-medium hover:bg-accent/90 disabled:opacity-60"
        >
          {pending ? "Submitting…" : "Submit report"}
        </button>
      </div>
    </div>
  );
}
