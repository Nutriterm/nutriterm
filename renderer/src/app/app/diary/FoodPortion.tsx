"use client";

import { useState, type ReactNode } from "react";
import { NUTRIENTS } from "@/lib/nutrients";
import { usePhone } from "../usePhone";
import { DiaryIcon, mealIcon } from "./DiaryIcon";
import { formatAmount } from "./NutrientTooltips";
import styles from "./FoodSheets.module.css";

export function MealPicker({ meals, meal, onPick, disabled }: {
  meals: string[];
  meal: string;
  onPick: (meal: string) => void;
  disabled?: boolean;
}) {
  const phone = usePhone();
  return (
    <div role="group" aria-label="Meal" className={`flex flex-wrap gap-2 ${styles.meals}`}>
      {meals.map((m) => (
        <button
          key={m}
          type="button"
          onClick={() => onPick(m)}
          disabled={disabled}
          aria-pressed={meal === m}
          data-meal={mealIcon(m)}
          className={`px-3 py-1.5 rounded-md border text-sm transition-colors duration-150 ${
            meal === m
              ? "border-accent bg-accent/10 text-foreground"
              : "border-border text-text-dim hover:border-accent/60 hover:bg-accent/5 hover:text-foreground"
          }`}
        >
          {phone && <DiaryIcon name={mealIcon(m)} size={18} />}
          {m}
        </button>
      ))}
    </div>
  );
}

type Amounts = { kcal: number | null; protein: number | null; carbs: number | null; fat: number | null };

/** How much of a food, as a phone asks it. */
export function PortionCard({ food, grams, unit, amount, onStep, usual, onUsual, children }: {
  /** Per 100 g. */
  food: Amounts;
  grams: number;
  unit: ReactNode;
  amount: ReactNode;
  onStep: (up: boolean) => void;
  /** The serving the food comes in. */
  usual?: string;
  onUsual: () => void;
  /** What there is to say about the amount. */
  children?: ReactNode;
}) {
  const share = (value: number) => value * grams / 100;
  const macros = [["Protein", food.protein], ["Carbs", food.carbs], ["Fat", food.fat]] as const;
  return (
    <div className={styles.portion}>
      <div className={styles.unit}>Serving Size{unit}</div>
      <div className={styles.amount}>
        <button type="button" aria-label="Less" onClick={() => onStep(false)}><DiaryIcon name="minus" size={22} /></button>
        <span>{amount}</span>
        <button type="button" aria-label="More" onClick={() => onStep(true)}><DiaryIcon name="plus" size={22} /></button>
      </div>
      {children}
      <div className={styles.energy}>
        {usual && (
          <button type="button" onClick={onUsual}>
            <DiaryIcon name="reset" size={14} />Standard · {usual}
          </button>
        )}
        {food.kcal !== null && <strong>{Math.round(share(food.kcal))} kcal</strong>}
      </div>
      {macros.some(([, value]) => value !== null) && (
        <div className={styles.macros}>
          {macros.map(([name, value]) => (
            <span key={name}>
              {name}<b>{value === null ? "—" : `${Math.round(share(value) * 10) / 10} g`}</b>
            </span>
          ))}
        </div>
      )}
    </div>
  );
}

/** Everything the catalog says about the portion, once it is asked. */
export function FoodBreakdown({ id, nutrients, grams }: {
  id: number;
  /** For a food that isn't in the catalog. */
  nutrients?: Record<string, number>;
  grams: number;
}) {
  const [found, setFound] = useState(nutrients);
  const [failed, setFailed] = useState(false);
  async function read() {
    if (found) return;
    setFailed(false);
    try {
      const reply = await fetch(`/api/catalog/food/${id}`);
      if (!reply.ok) throw new Error();
      setFound((await reply.json()).nutrients ?? {});
    } catch {
      setFailed(true);
    }
  }
  const rows = NUTRIENTS.filter((n) => found?.[n.id] != null);
  return (
    <details className={styles.breakdown} onToggle={(event) => { if (event.currentTarget.open) void read(); }}>
      <summary>Nutritional Breakdown<DiaryIcon name="down" size={15} /></summary>
      {failed ? <p role="alert">Couldn’t read this food. Close this and try again.</p> : (
        <dl>
          {rows.map((n) => [
            <dt key={n.id}>{n.name}</dt>,
            <dd key={n.id + "g"}>{formatAmount(found![n.id] * grams / 100)} {n.unit}</dd>,
          ])}
        </dl>
      )}
    </details>
  );
}
