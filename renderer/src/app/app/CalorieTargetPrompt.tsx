"use client";

import { useEffect, useState } from "react";
import { useRouter } from "next/navigation";
import { ModalOverlay } from "./diary/ModalOverlay";

/**
 * Shared "calorie target lives in your profile" prompt.
 *
 * Calorie targets aren't stored in `nutrient_targets` like the other
 * RDAs — they're computed from BMR/TDEE + activity level + weight
 * goal on the user_profile, so editing them in-place would silently
 * no-op. Rather than hiding the affordance entirely (the old
 * behaviour, which made every other nutrient clickable but Energy a
 * dead row), surface a modal that explains where the controls live
 * and offers a one-click jump to /app/profile.
 *
 * Mounted once per page tree (diary, nutrients) and triggered via
 * `dispatchOpenCalorieTargetPrompt()` from any nested component —
 * mirrors the dispatch pattern of NutrientTargetEditor so the calling
 * widgets stay decoupled from the modal's local state.
 */
export const OPEN_CALORIE_TARGET_PROMPT_EVENT =
  "nutriterm:open-calorie-target-prompt";

export function dispatchOpenCalorieTargetPrompt(): void {
  if (typeof window === "undefined") return;
  window.dispatchEvent(new CustomEvent(OPEN_CALORIE_TARGET_PROMPT_EVENT));
}

/**
 * Wraps an arbitrary chunk of UI in a button that opens the calorie-
 * target prompt. Used on the diary view to make the Calories StatCard
 * and macro progress bar clickable — the calling site stays minimal
 * (just wrap the existing markup) and the dispatch wiring lives here.
 *
 * Renders as a real <button> so it's keyboard-activatable and gets a
 * focus ring; the wrapped children render unchanged inside it.
 */
export function CalorieClickArea({
  children,
  className,
  ariaLabel,
}: {
  children: React.ReactNode;
  className?: string;
  ariaLabel?: string;
}) {
  return (
    <button
      type="button"
      onClick={dispatchOpenCalorieTargetPrompt}
      aria-label={ariaLabel ?? "Open calorie-target settings"}
      className={`text-left cursor-pointer hover:opacity-90 transition focus:outline-none focus-visible:ring-2 focus-visible:ring-accent rounded-lg ${className ?? ""}`}
    >
      {children}
    </button>
  );
}

export function CalorieTargetPrompt() {
  const router = useRouter();
  const [open, setOpen] = useState(false);

  useEffect(() => {
    const onOpen = () => setOpen(true);
    window.addEventListener(OPEN_CALORIE_TARGET_PROMPT_EVENT, onOpen);
    return () => {
      window.removeEventListener(OPEN_CALORIE_TARGET_PROMPT_EVENT, onOpen);
    };
  }, []);

  if (!open) return null;

  // ModalOverlay gives it dialog semantics, keeps Tab inside, closes
  // on Escape or a click on the backdrop, and hands focus back to the
  // row or card that opened it.
  return (
    <ModalOverlay
      onClose={() => setOpen(false)}
      labelledBy="calorie-target-prompt-title"
      className="w-full max-w-sm"
    >
      <h2
        id="calorie-target-prompt-title"
        className="text-lg font-bold mb-2"
      >
        Calorie target lives in your profile
      </h2>
      <p className="text-sm text-text-dim mb-5">
        Calories are computed from your BMR, activity level, and weight
        goal — not edited directly like the other nutrient targets.
        Open your profile to adjust those inputs?
      </p>
      <div className="flex justify-end gap-2">
        <button
          type="button"
          onClick={() => setOpen(false)}
          className="rounded-md border border-border px-3 py-1.5 text-sm hover:bg-surface/60 transition"
        >
          Cancel
        </button>
        <button
          type="button"
          onClick={() => {
            setOpen(false);
            router.push("/app/profile");
          }}
          className="rounded-md bg-accent px-3 py-1.5 text-sm text-background font-semibold hover:opacity-90 transition"
        >
          Go to profile
        </button>
      </div>
    </ModalOverlay>
  );
}
