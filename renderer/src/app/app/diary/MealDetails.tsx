"use client";

import { useLayoutEffect, useRef, useState, useTransition } from "react";
import { useRouter } from "next/navigation";
import { numberHint } from "@/lib/numbers";
import { attempt, useSaveOnce, useUnsaved } from "@/lib/unsaved";
import { localDiary } from "../installed/mode";
import { changedElsewhere } from "./action-result";
import { updateDiaryEntryServing } from "./actions";
import { formatGrams, loggedAmount, parseAmount, validAmount } from "./portions";
import type { EntryItem, Macros } from "./mealOrder";
import styles from "./Meals.module.css";

const MACROS = [
  { key: "protein", label: "Protein", unit: "P", kcal: 4 },
  { key: "carbs", label: "Carbs", unit: "C", kcal: 4 },
  { key: "fat", label: "Fat", unit: "F", kcal: 9 },
] as const;

export function MealCalories({ kcal }: { kcal: number }) {
  return <span className={styles.calories}><b>{Math.round(kcal)}</b> kcal</span>;
}

export function MacroBar({ meal, totals }: { meal: string; totals: Macros }) {
  // Shares of energy from the three macros. Keep the food database's
  // calorie count for the header, even if the two totals differ.
  const energy = MACROS.map((m) => Math.max(0, totals[m.key]) * m.kcal);
  const sum = energy.reduce((a, b) => a + b, 0);
  if (!(sum > 0)) return null;
  return (
    <div role="group" aria-label={`Macro split for ${meal}`}>
      <div className={styles.bar} aria-hidden="true">
        {MACROS.map(({ key }, i) => energy[i] > 0 && (
          <i key={key} className={styles[key]} style={{ flexGrow: energy[i] }} />
        ))}
      </div>
      <div className={styles.legend}>
        {MACROS.map(({ key, label }, i) => (
          <span key={key}>
            <i className={styles[key]} aria-hidden="true" />
            <span>{label}</span> <b>{Math.round(totals[key])} g</b>{" "}
            <small>({Math.round(100 * energy[i] / sum)}%)</small>
          </span>
        ))}
      </div>
    </div>
  );
}

export function foodName(entry: EntryItem) {
  return entry.foodDescription ?? (entry.foodId == null ? "Custom food" : `Food #${entry.foodId}`);
}

function amount(entry: EntryItem) {
  const { qty, portion } = loggedAmount(entry.gramWeight, entry.servingQty, entry.servingUnit);
  const unit = portion?.desc ?? "g";
  const suffix = /^\d/.test(unit) ? `× ${unit}` : unit;
  const weight = formatGrams(entry.gramWeight) + " g";
  const count = qty === 1 && /^\d/.test(unit) ? unit : `${qty} ${suffix}`;
  const label = !portion ? weight : entry.perServing ? count : `${count} · ${weight}`;
  return { qty, suffix, label, gramsPerUnit: portion?.g ?? 1, unit };
}

export function EntryValues({ macros }: { macros: Macros | null }) {
  return (
    <span className={styles.values}>
      {macros && (
        <>
          <span className={styles.energy}>{Math.round(macros.kcal)} <small>kcal</small></span>
          {MACROS.map(({ key, label, unit }) => (
            <span key={key} className={Math.round(macros[key]) ? styles[key] : styles.zero} title={`${label} (g)`}>
              {Math.round(macros[key])}<small>{unit}</small>
            </span>
          ))}
        </>
      )}
    </span>
  );
}

/** Shared by the editor button and its non-interactive drag preview. */
export function EntryDetails({ entry, edit, move }: {
  entry: EntryItem;
  edit?: () => void;
  move?: React.KeyboardEventHandler;
}) {
  const { macros, foodBrand } = entry;
  const name = foodName(entry);
  const { label: serving, unit } = amount(entry);
  const spoken = macros
    ? [`${Math.round(macros.kcal)} kcal`, ...MACROS.map((m) => `${Math.round(macros[m.key])} g ${m.label.toLowerCase()}`)]
    : ["Nutrition unavailable"];
  const contents = (
    <>
      <span className={styles.name}>
        {name}{foodBrand && <span> · {foodBrand}</span>}
      </span>
      <EntryValues macros={macros} />
    </>
  );
  return edit ? (
    <button
      type="button"
      className={styles.details}
      aria-label={[name, foodBrand, serving, ...spoken].filter(Boolean).join(", ")}
      aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
      title={`${name} · Click to edit · Alt+↑/↓ to move`}
      onClick={edit}
      onKeyDown={move}
      data-entry={entry.id}
      data-grams={unit === "g"}
    >
      {contents}
    </button>
  ) : (
    <>
      <div className={styles.details} data-grams={unit === "g"}>{contents}</div>
      <span className={styles.amount}>{serving}</span>
    </>
  );
}

export function EntryAmount({ entry }: { entry: EntryItem }) {
  const router = useRouter();
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState("");
  // What was opened. The food may change elsewhere while someone types.
  const [opened, setOpened] = useState(entry);
  const [replace, setReplace] = useState(false);
  const [error, setError] = useState("");
  const [focus, setFocus] = useState(true);
  const [pending, startTransition] = useTransition();
  const button = useRef<HTMLButtonElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const restoreFocus = useRef(false);
  const serving = amount(editing ? opened : entry);
  const label = `Amount of ${foodName(entry)}`;

  useLayoutEffect(() => {
    if (!editing && restoreFocus.current) {
      button.current?.focus();
      restoreFocus.current = false;
    }
  }, [editing]);

  function close() {
    setEditing(false);
    setError("");
  }

  // The row shows the new amount at once. The field only comes back, with
  // what was typed, when it couldn't be saved.
  const saving = useRef<Promise<boolean>>(undefined);
  const save = useSaveOnce(editing && text !== String(serving.qty), async () => {
    const { qty: was, gramsPerUnit, unit } = amount(opened);
    const qty = parseAmount(text);
    const grams = qty * gramsPerUnit;
    if (!validAmount(qty, grams)) {
      setError(numberHint(text) || "Enter an amount above zero and no more than 100,000 g.");
      return false;
    }
    close();
    if (qty === was) return true;
    return saving.current = attempt(startTransition, async () => {
      const result = await updateDiaryEntryServing({
        id: entry.id, serving_qty: qty, serving_unit: unit, gram_weight: grams,
        ...(localDiary && !replace && { seen: {
          serving_qty: opened.servingQty, serving_unit: opened.servingUnit, gram_weight: opened.gramWeight,
        } }),
      });
      if (!("error" in result && result.error)) return true;
      if (changedElsewhere(result)) setReplace(true);
      setError(result.error);
      setFocus(document.activeElement === button.current);
      setEditing(true);
      return false;
    }, router.refresh);
  }, () => field.current);
  // Apart from the edit itself, as another can begin before this is saved.
  useUnsaved(pending, () => saving.current!, () => field.current);

  return (
    <>
      <button
        ref={button}
        type="button"
        className={styles.amount}
        hidden={editing}
        aria-label={`${label}: ${serving.label}`}
        title={`Change amount · ${serving.label}`}
        onClick={() => {
          setOpened(entry);
          setReplace(false);
          setText(String(serving.qty));
          setFocus(true);
          setEditing(true);
        }}
      >
        {serving.label}
      </button>
      {editing && (
        <span className={styles.amountEditor} data-unsaved="">
          <input
            ref={field}
            autoFocus={focus}
            type="text"
            inputMode="decimal"
            aria-label={label}
            aria-invalid={!!error}
            value={text}
            onFocus={(event) => event.currentTarget.select()}
            onChange={(event) => {
              setText(event.target.value);
              setError("");
            }}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing || (event.key !== "Escape" && event.key !== "Enter")) return;
              event.preventDefault();
              restoreFocus.current = true;
              if (event.key === "Enter") void save();
              else close();
            }}
            onBlur={(event) => {
              restoreFocus.current = false;
              if (editing && !event.currentTarget.closest("[inert]")) void save();
            }}
          />
          <span>{serving.suffix}</span>
        </span>
      )}
      {error && <span role="alert" className={styles.error}>{error}</span>}
    </>
  );
}
