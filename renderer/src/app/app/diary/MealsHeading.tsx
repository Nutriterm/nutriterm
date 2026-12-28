"use client";

import { useContext, useId, useState, useSyncExternalStore, useTransition } from "react";
import { useRouter } from "next/navigation";
import { arrayMove } from "@dnd-kit/sortable";
import { leave } from "@/lib/unsaved";
import { usePhone } from "../usePhone";
import { alertIfFailed } from "./action-result";
import { reorderDailyMeals } from "./actions";
import { AddMealButton, DeleteMealButton, MealNameEditor } from "./DiaryActions";
import { DiaryIcon } from "./DiaryIcon";
import { MealTime } from "./MealTime";
import { ModalOverlay } from "./ModalOverlay";
import { RowSelection } from "./RowSelection";
import type { MealGroup } from "./mealOrder";
import styles from "./MealsHeading.module.css";

// The meals a phone shows open, by name, until the page is loaded again.
// The first one is until somebody folds it.
const chosen = new Map<string, boolean>();
const watching = new Set<() => void>();
let changes = 0;
function watch(update: () => void) {
  watching.add(update);
  return () => { watching.delete(update); };
}

export function openMeals(names: string[], open = true) {
  for (const name of names) chosen.set(name, open);
  changes++;
  for (const update of watching) update();
}

export function useOpenMeals() {
  useSyncExternalStore(watch, () => changes, () => 0);
  return (name: string, first: boolean) => chosen.get(name) ?? first;
}

export function MealsHeading({ date, meals }: { date: string; meals: MealGroup[] }) {
  const phone = usePhone();
  const selection = useContext(RowSelection);
  const isOpen = useOpenMeals();
  const [managing, setManaging] = useState(false);
  if (!phone) return <><h2>Meals</h2><AddMealButton date={date} /></>;

  const open = meals.some((group, index) => isOpen(group.meal, !index));
  // Selecting and pasting show every meal.
  const folds = !selection?.active && selection?.pasteInto === undefined;
  return (
    <>
      <h2>
        <button type="button" className={styles.heading} aria-haspopup="dialog" title="Manage meals"
          onClick={() => setManaging(true)}>
          Meals<DiaryIcon name="down" size={14} />
        </button>
      </h2>
      <AddMealButton date={date} />
      {selection && (
        <button type="button" className={styles.tool} aria-pressed={selection.active} onClick={selection.toggle}>
          <DiaryIcon name="copy" size={15} />Copy
        </button>
      )}
      {folds && (
        <button type="button" className={styles.tool}
          onClick={() => openMeals(meals.map((group) => group.meal), !open)}>
          {open ? "Collapse All" : "Expand All"}
        </button>
      )}
      {managing && <ManageMeals date={date} meals={meals} onClose={() => leave(() => setManaging(false))} />}
    </>
  );
}

/** Names, times and order, for the controls a phone has no room for beside
 *  each meal. */
function ManageMeals({ date, meals, onClose }: { date: string; meals: MealGroup[]; onClose: () => void }) {
  const titleId = useId();
  const router = useRouter();
  const [pending, startTransition] = useTransition();

  function move(index: number, step: number) {
    const names = arrayMove(meals.map((group) => group.meal), index, index + step);
    startTransition(async () => {
      alertIfFailed(await reorderDailyMeals({ date, orderedMealNames: names }));
      await router.refresh();
    });
  }

  return (
    <ModalOverlay labelledBy={titleId} onClose={onClose} className="w-full max-w-md">
      <h2 id={titleId} className={styles.title}>Manage Meals</h2>
      <ul className={styles.meals}>
        {meals.map(({ meal, time, entries, revision }, index) => (
          <li key={meal}>
            {[-1, 1].map((step) => (
              <button key={step} type="button" className={styles.move} data-step={step}
                aria-label={`Move ${meal} ${step < 0 ? "up" : "down"}`}
                disabled={pending || !meals[index + step]} onClick={() => move(index, step)}>
                <DiaryIcon name="down" size={15} />
              </button>
            ))}
            <span className={styles.name}><MealNameEditor date={date} meal={meal} /></span>
            <MealTime date={date} meal={meal} time={time} />
            <DeleteMealButton date={date} meal={meal} entryCount={entries.length} revision={revision} />
          </li>
        ))}
      </ul>
      <button type="button" className={styles.add} onClick={() => {
        onClose();
        document.querySelector<HTMLElement>("[data-new-meal]")?.click();
      }}>
        <DiaryIcon name="plus" size={18} />New Meal
      </button>
    </ModalOverlay>
  );
}
