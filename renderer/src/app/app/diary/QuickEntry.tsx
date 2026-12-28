"use client";

import { useId, useRef, useState, useTransition, type FormEvent } from "react";
import { useRouter } from "next/navigation";
import { LIMITS, readNumber, within } from "@/lib/numbers";
import { NumberInput } from "../NumberInput";
import { addQuickCalories, createCustomFood } from "./actions";
import { limitError } from "./limits";
import { usePhone } from "../usePhone";
import { MealPicker } from "./FoodPortion";
import { ModalOverlay } from "./ModalOverlay";
import { SheetTitle } from "./SheetControls";
import { validAmount } from "./portions";
import sheet from "./FoodSheets.module.css";

const fields = [
  ["1008", "Calories (kcal)"],
  ["1003", "Protein (g)"],
  ["1005", "Carbs (g)"],
  ["1004", "Fat (g)"],
] as const;
const input = "mt-1.5 block w-full min-w-0 rounded-md border border-border bg-surface px-2.5 py-2 text-sm text-foreground";

export function QuickEntry({ date, meals, meal, setMeal, back, onClose }: {
  date: string;
  meals: string[];
  meal: string;
  setMeal: (value: string) => void;
  back: () => void;
  onClose: () => void;
}) {
  const router = useRouter();
  const titleId = useId();
  const [error, setError] = useState("");
  const [pending, start] = useTransition();
  const saving = useRef(false);
  const phone = usePhone();

  function save(write: () => Promise<{error?: string}>) {
    setError("");
    saving.current = true;
    start(async () => {
      const result = await write();
      if (result.error) {
        saving.current = false;
        return setError(result.error);
      }
      router.refresh();
      onClose();
    });
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (saving.current) return;
    const data = new FormData(event.currentTarget);
    const grams = readNumber(String(data.get("grams")));
    const kcal = readNumber(String(data.get("1008")));
    const name = String(data.get("name") ?? "").trim();
    if (!data.get("grams")) {
      if (name || fields.slice(1).some(([id]) => data.get(id))) {
        return setError("Add a portion weight to save a name or macros.");
      }
      if (!(kcal >= 1 && kcal <= 99_999)) return setError("Enter 1 to 99,999 kcal.");
      return save(() => addQuickCalories({date, meal, kcal}));
    }
    if (!validAmount(1, grams)) return setError("Enter a weight above zero, up to 100,000 g.");
    // Accept totals as written on the label. The shared library stores
    // nutrients per 100 g and keeps missing nutrients distinct from zero.
    const nutrients: Record<string, number> = {};
    for (const [id, label] of fields) {
      const value = data.get(id);
      if (!value && id !== "1008") continue;
      const amount = readNumber(String(value)) * 100 / grams;
      if (!value || !within(amount, LIMITS.foodNutrient)) {
        return setError(`Check the value for ${label}.`);
      }
      nutrients[id] = amount;
    }
    const description = name || `Quick entry · ${kcal} kcal`;
    const invalid = limitError("Food name", description);
    if (invalid) return setError(invalid);
    save(() => createCustomFood({
      date, meal, description, brand: null, serving_name: "portion",
      serving_weight_g: grams, serving_qty: 1, nutrients,
    }));
  }

  return (
    <ModalOverlay onClose={pending ? undefined : onClose} labelledBy={titleId}
      className="w-[450px] max-w-full max-h-[90vh] overflow-y-auto">
      {phone ? <SheetTitle id={titleId} back={pending ? undefined : back}>Quick Add</SheetTitle> : <>
        <h2 id={titleId} className="text-lg font-bold">Quick entry</h2>
        <p className="mt-1 mb-4 text-sm text-text-dim">
          Enter calories and press Enter. Add a weight to save a named food or macros.
        </p>
      </>}
      <form className={sheet.form} onSubmit={submit} onInput={() => setError("")}
        onKeyDown={e => { if (e.key === "Enter" && e.repeat) e.preventDefault(); }}>
        <div data-sheet-body="">
        <fieldset disabled={pending} className="grid grid-cols-2 gap-3 min-w-0 text-xs text-text-dim">
          <label>{fields[0][1]}
            <NumberInput name="1008" autoFocus required min="0" step="any" className={input} />
          </label>
          <label>Portion weight (g)
            <NumberInput name="grams" placeholder="Optional" min="0" max="100000" step="any" className={input} />
          </label>
          <label className="col-span-2">Name (optional)
            <input name="name" placeholder="Quick entry" className={input} />
          </label>
          <details className="col-span-2">
            <summary className="cursor-pointer py-1 text-accent">Add macros (optional)</summary>
            <div className="mt-1 grid grid-cols-3 gap-2">
              {fields.slice(1).map(([id, label]) => (
                <label key={id}>{label}
                  <NumberInput name={id} min="0" step="any" className={input} />
                </label>
              ))}
            </div>
          </details>
          {phone ? <div className="col-span-2"><MealPicker meals={meals} meal={meal} onPick={setMeal} /></div>
            : <label className="col-span-2">Meal
            <select value={meal} onChange={event => setMeal(event.target.value)} className={input}>
              {meals.map(name => <option key={name}>{name}</option>)}
            </select>
          </label>}
        </fieldset>
        {phone && <p className="text-text-dim">Add a weight to save a named food or macros.</p>}
        {error && <p role="alert" className="mt-2 text-sm text-[var(--danger)]">{error}</p>}
        </div>
        <div data-sheet-foot="" className="mt-5 flex items-center justify-between gap-2 text-sm">
          {!phone && <button type="button" disabled={pending} className="text-text-dim hover:text-accent" onClick={back}>Back to search</button>}
          <button type="submit" data-sheet-action="main" disabled={pending} className="rounded-md bg-accent px-3 py-2 font-semibold text-background">
            {pending ? "Adding…" : "Add to diary"}
          </button>
        </div>
      </form>
    </ModalOverlay>
  );
}
