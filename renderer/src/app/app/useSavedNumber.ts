import { useEffect, useRef, useState, useTransition } from "react";
import { useRouter } from "next/navigation";
import { numberHint, readNumber } from "@/lib/numbers";
import { attempt, useUnsaved } from "@/lib/unsaved";
import { alertIfFailed, changedElsewhere } from "./diary/action-result";
import { localDiary } from "./installed/mode";

/** What a change was made from. A save that carries it is refused once if
 *  another program has saved something else since. */
export type From = { seen: number | null };

/**
 * A number that saves itself on Enter, when the field is left and before the
 * page changes. An empty field clears it. Text that can't be read or saved
 * stays, with `failed` to show next to "Unsaved".
 */
export function useSavedNumber({ value, format = String, save: send }: {
  value: number | null;
  format?: (value: number) => string;
  save: (value: number | null, ...from: From[]) => Promise<unknown>;
}) {
  const shown = value === null ? "" : format(value);
  const [text, setText] = useState(shown);
  const [edited, setEdited] = useState(false);
  const [failed, setFailed] = useState("");
  const [pending, startTransition] = useTransition();
  const router = useRouter();
  // Saves can start before React has drawn the last key.
  const typed = useRef<string>(undefined);
  const base = useRef<From | undefined>({ seen: value });
  const running = useRef<{ text: string; saved: Promise<boolean> }>(undefined);
  const field = useRef<HTMLInputElement>(null);

  // Take in changes made elsewhere, but never over something being typed.
  useEffect(() => {
    if (typed.current !== undefined) return;
    base.current = { seen: value };
    setText(shown);
  }, [value, shown]);

  function done() {
    typed.current = undefined;
    setEdited(false);
    setFailed("");
  }
  function discard() {
    done();
    base.current = { seen: value };
    setText(shown);
  }

  async function save(): Promise<boolean> {
    // One at a time, so each knows what the one before it left.
    while (running.current) {
      if (running.current.text === typed.current) return running.current.saved;
      await running.current.saved;
    }
    const now = typed.current;
    if (now === undefined) return true;
    const next = now.trim() ? readNumber(now) : null;
    if (Number.isNaN(next)) {
      setFailed(numberHint(now) || "Retry");
      return false;
    }
    const from = base.current;
    // The display may be less precise than what is saved.
    if (from && (next === from.seen || (next !== null && from.seen !== null &&
        (now === format(from.seen) || Math.abs(next - from.seen) < 1e-9)))) {
      done();
      setText(next === null ? "" : format(next));
      return true;
    }
    const saved = attempt(startTransition, async () => {
      const result = await (localDiary && from ? send(next, from) : send(next));
      running.current = undefined;
      if (alertIfFailed(result)) {
        if (!localDiary) {
          discard();
          return true;
        }
        // Said once. Saving the same again replaces it.
        if (changedElsewhere(result)) base.current = undefined;
        setFailed("Retry");
        return false;
      }
      base.current = { seen: next };
      if (typed.current === now) done();
      return true;
    }, router.refresh);
    running.current = { text: now, saved };
    return saved;
  }

  return {
    field, text, edited, failed, pending, discard,
    commit: useUnsaved(edited, save, () => field.current),
    type(next: string) {
      typed.current = next;
      setText(next);
      setEdited(true);
    },
    /** What the diary holds once a save in progress is done. */
    async latest() {
      while (running.current) await running.current.saved;
      return base.current;
    },
  };
}
