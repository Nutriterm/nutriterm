import { useState, type InputHTMLAttributes, type KeyboardEvent, type Ref } from "react";
import { numberError, readNumber } from "@/lib/numbers";

type Limits = { min?: number | string; max?: number | string; step?: number | string };
type Props = Omit<InputHTMLAttributes<HTMLInputElement>, "type" | keyof Limits> & Limits & {
  ref?: Ref<HTMLInputElement>;
};

function problem(text: string, { min, max, step = 1 }: Limits) {
  if (!text.trim()) return ""; // Up to `required`.
  const unread = numberError(text);
  if (unread) return unread;
  const n = readNumber(text);
  if (min !== undefined && n < Number(min)) return `Enter ${min} or more.`;
  if (max !== undefined && n > Number(max)) return `Enter ${max} or less.`;
  return Number(step) === 1 && !Number.isInteger(n) ? "Enter a whole number." : "";
}

function stepped(text: string, up: boolean, { min, max, step = 1 }: Limits) {
  const now = text.trim() ? readNumber(text) : 0;
  if (Number.isNaN(now)) return null;
  const by = Number(step) || 1; // "any" moves by one from wherever it is.
  const from = step === "any" ? now : Number(min ?? 0);
  const count = (now - from) / by;
  const next = from + by * (up ? Math.floor(count + 1e-9) + 1 : Math.ceil(count - 1e-9) - 1);
  const within = Math.max(Number(min ?? -Infinity), Math.min(Number(max ?? Infinity), next));
  return String(Number(within.toPrecision(12)));
}

/**
 * A number field that keeps what was typed. A browser's own number field
 * drops the comma from "72,5" or hides unreadable text, and which of the two
 * depends on the browser. The arrows and limits work as they do there.
 */
export function NumberInput({ min, max, step, ref, onChange, onKeyDown, ...props }: Props) {
  const limits = { min, max, step };
  const now = typeof props.value === "string" ? readNumber(props.value) : NaN;
  function arrow(event: KeyboardEvent<HTMLInputElement>) {
    onKeyDown?.(event);
    const field = event.currentTarget;
    if (event.defaultPrevented || field.readOnly || (event.key !== "ArrowUp" && event.key !== "ArrowDown")
      || event.shiftKey || event.ctrlKey || event.altKey || event.metaKey) return;
    event.preventDefault();
    const next = stepped(field.value, event.key === "ArrowUp", limits);
    if (next === null || next === field.value) return;
    // Through the DOM, so controlled fields and forms both hear of it.
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field, next);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  }
  // An iPhone's number pad has no minus.
  const keys = Number(min) < 0 ? "text" : "decimal";
  return <input role="spinbutton" inputMode={keys} autoComplete="off" {...props} type="text"
    aria-valuemin={min === undefined ? undefined : Number(min)}
    aria-valuemax={max === undefined ? undefined : Number(max)}
    aria-valuenow={Number.isNaN(now) ? undefined : now}
    ref={field => {
      field?.setCustomValidity(problem(field.value, limits));
      if (typeof ref === "function") ref(field);
      else if (ref) ref.current = field;
    }}
    onChange={event => {
      event.currentTarget.setCustomValidity(problem(event.currentTarget.value, limits));
      onChange?.(event);
    }}
    onKeyDown={arrow} />;
}

/** The same field for a form that holds numbers. Text that can't be read
 *  gives NaN, which the form refuses, and stays until it is corrected. */
export function NumberField({ value, onValue, onBlur, ...props }: Omit<Props, "value" | "onChange"> & {
  value: number | null;
  onValue: (value: number | null) => void;
}) {
  // `from` is the value the form made of this text. Any other value came
  // from somewhere else, and replaces it.
  const [draft, setDraft] = useState<{ text: string; from?: number | null }>();
  if (draft && draft.from === undefined) setDraft({ text: draft.text, from: value });
  else if (draft && !Object.is(draft.from, value)) setDraft(undefined);
  return <NumberInput {...props} value={draft?.text ?? (value === null || Number.isNaN(value) ? "" : String(value))}
    onChange={event => {
      const text = event.target.value;
      setDraft({ text });
      onValue(text.trim() ? readNumber(text) : null);
    }}
    onBlur={event => {
      if (draft && !Number.isNaN(readNumber(draft.text))) setDraft(undefined);
      onBlur?.(event);
    }} />;
}
