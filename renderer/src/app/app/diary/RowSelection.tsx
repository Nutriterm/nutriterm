"use client";

import { createContext, useContext } from "react";

export type RowKey = `meal:${string}` | `entry:${string}` | `activity:${string}`;
export const RowSelection = createContext<{
  active: boolean;
  pasteInto?: string;
  loggingMeal?: () => string | undefined;
  toggle: () => void;
  marked: (key: RowKey) => boolean | "mixed";
} | null>(null);

// The desktop selection layer handles clicks on the whole row, including this control.
export function RowCheck({ row, label }: { row: RowKey; label: string }) {
  const selection = useContext(RowSelection);
  if (!selection?.active) return null;
  const marked = selection.marked(row);
  return <button type="button" role="checkbox" aria-checked={marked} aria-label={"Select " + label}
    data-row-check="">
    <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor">
      <rect x="1.5" y="1.5" width="13" height="13" rx="3" />
      {marked && <path d={marked === "mixed" ? "M5 8h6" : "m4.5 8 2.3 2.5 4.7-5"}
        strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" />}
    </svg>
  </button>;
}
