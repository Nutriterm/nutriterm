import { useLayoutEffect, useState, useTransition, type ChangeEvent } from "react";
import { useRouter } from "next/navigation";
import { readNumber } from "@/lib/numbers";
import { attempt } from "@/lib/unsaved";
import { alertIfFailed, changedElsewhere } from "../diary/action-result";
import { updateNutrientTarget } from "./actions";
import { localDiary } from "../installed/mode";
import { useSavedNumber } from "../useSavedNumber";

type Target = {
  id: string;
  currentRda: number | null;
  currentUl: number | null;
  defaultRda: number | null;
  defaultUl: number | null;
};

/** Two decimals are enough to read a list by. Below that a number stays whole. */
export function shortNumber(text: string) {
  const value = text.trim() ? readNumber(text) : NaN;
  return Number.isNaN(value) ? text : String(Number(value.toFixed(2)) || value);
}

/** A saved number that is short until its field has the focus. Only what is
 *  shown is short: leaving the field as it was saves nothing. */
function useShortNumber(options: Parameters<typeof useSavedNumber>[0]) {
  const { field, text, type, ...input } = useSavedNumber(options);
  const [focused, setFocused] = useState(false);
  const short = shortNumber(text);
  // Tab selects a field's text, and the whole number then takes its place.
  useLayoutEffect(() => {
    if (focused && field.current!.value !== short) field.current!.select();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focused]);
  return {
    ...input,
    props: {
      ref: field,
      value: focused || input.edited ? text : short,
      onChange: (event: ChangeEvent<HTMLInputElement>) => type(event.target.value),
      onFocus: () => setFocused(true),
      onBlur: () => {
        setFocused(false);
        void input.commit();
      },
    },
  };
}

// Key the row by its nutrient alone. The fields take in Reset all and
// changes made elsewhere themselves, and keep what is being typed.
export function useTargetInput(target: Target) {
  const rda = useShortNumber({
    value: target.currentRda,
    save: (value, from) => updateNutrientTarget({ nutrient_id: target.id, rda: value, ...(from && { seen: { rda: from.seen } }) }),
  });
  const ul = useShortNumber({
    value: target.currentUl,
    save: (value, from) => updateNutrientTarget({ nutrient_id: target.id, ul: value, ...(from && { seen: { ul: from.seen } }) }),
  });
  const [isPending, startTransition] = useTransition();
  const [failed, setFailed] = useState<"" | "again" | "replace">("");
  const router = useRouter();

  function resetBoth() {
    void attempt(startTransition, async () => {
      const [from, fromUl] = await Promise.all([rda.latest(), ul.latest()]);
      const seen = localDiary && failed !== "replace" && { seen: { rda: from?.seen, ul: fromUl?.seen } };
      const result = await updateNutrientTarget({ nutrient_id: target.id, rda: null, ul: null, ...seen });
      if (alertIfFailed(result)) {
        if (localDiary) setFailed(changedElsewhere(result) ? "replace" : "again");
        return false;
      }
      setFailed("");
      rda.discard();
      ul.discard();
      return true;
    }, router.refresh);
  }
  const rdaIsCustom = target.currentRda !== target.defaultRda;
  const ulIsCustom = target.currentUl !== target.defaultUl;
  return {
    rda, ul, isPending: isPending || rda.pending || ul.pending, rdaIsCustom, ulIsCustom,
    anyCustom: rdaIsCustom || ulIsCustom, resetBoth,
    unsaved: rda.edited || ul.edited || !!failed,
    failed: rda.failed || ul.failed || (failed && "Retry"),
    retry: rda.failed ? rda.commit : ul.failed ? ul.commit : resetBoth,
  };
}
