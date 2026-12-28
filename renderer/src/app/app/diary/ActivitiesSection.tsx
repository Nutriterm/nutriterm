"use client";

import { useOptimistic, startTransition } from "react";
import { useRouter } from "next/navigation";
import { ActivityDeleteButton, QuickActivityAdd } from "./DiaryActions";
import type { ActivityEntry } from "@/lib/db/diary";
import { activityIcon, DiaryIcon } from "./DiaryIcon";
import styles from "./ActivitiesSection.module.css";
import energy from "./EnergyTile.module.css";
import { RowCheck } from "./RowSelection";

const kcal = new Intl.NumberFormat("en-US", { maximumFractionDigits: 0 });

interface Props {
  date: string;
  initial: ActivityEntry[];
  weightKg: number | null;
  editActivity?: React.ComponentType<{ activity: ActivityEntry; weightKg: number | null; children: React.ReactNode }>;
}

type Action =
  | { type: "add"; row: ActivityEntry }
  | { type: "remove"; id: string };

function reducer(state: ActivityEntry[], action: Action): ActivityEntry[] {
  switch (action.type) {
    case "add":
      return [...state, action.row];
    case "remove":
      return state.filter((a) => a.id !== action.id);
  }
}

/**
 * Renders the day's activities + the add button as a single client
 * component so we can use {@link useOptimistic} for instant feedback.
 *
 * Show the change immediately, then refresh the diary to reconcile
 * the saved IDs, calorie estimates and deletions.
 */
export function ActivitiesSection({ date, initial, weightKg, editActivity: Editor }: Props) {
  const router = useRouter();
  const [activities, dispatch] = useOptimistic(initial, reducer);
  const counted = activities.reduce((sum, a) => sum + (a.included ? a.kcal : 0), 0);

  function optimisticAdd(row: ActivityEntry) {
    dispatch({ type: "add", row });
  }
  function optimisticRemove(id: string) {
    dispatch({ type: "remove", id });
  }

  return (
    <div className={styles.activities}>
      <div className={energy.heading} data-section-bar="">
        <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor"
          strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round">
          <path d="M2 12h5l3-9 4 18 3-9h5" />
        </svg>
        <h2>Activities</h2>
        {activities.length > 0 && (
          <span className={styles.counted}>
            {counted > 0 ? "+" : ""}{kcal.format(counted)} kcal
          </span>
        )}
      </div>
      <QuickActivityAdd
        date={date}
        weightKg={weightKg}
        onOptimisticAdd={(row) => {
          startTransition(() => {
            optimisticAdd(row);
            router.refresh();
          });
        }}
      />
      {activities.length > 0 && (
        <ul className={styles.list}>
          {activities.map((a) => (
            <li key={a.id} className={styles.item} data-included={a.included}
              data-diary-row={"activity:" + a.id} inert={a.id.startsWith("optimistic-")} tabIndex={-1}>
              <span className={styles.sport}><DiaryIcon name={activityIcon(a.name)} size={21} /></span>
              <div className={styles.name}>
                <RowCheck row={`activity:${a.id}`} label={a.name} />
                {Editor ? <Editor activity={a} weightKg={weightKg}>{a.name}</Editor> : <span>{a.name}</span>}
                {a.duration_minutes !== null && <small>({a.duration_minutes} min)</small>}
              </div>
              <span className={styles.status}>
                <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" stroke="currentColor"
                  strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
                  <circle cx="8" cy="8" r="6.5" />
                  <path d={a.included ? "M5 8l2 2 4-4" : "M5 8h6"} />
                </svg>
                {a.included ? "Counted" : "Excluded"}
              </span>
              <span className={styles.value}>{kcal.format(a.kcal)} kcal</span>
              <ActivityDeleteButton
                id={a.id}
                name={a.name}
                onOptimisticRemove={() => {
                  startTransition(() => {
                    optimisticRemove(a.id);
                    router.refresh();
                  });
                }}
              />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
