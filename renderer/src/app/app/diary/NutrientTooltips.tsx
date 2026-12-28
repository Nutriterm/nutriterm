"use client";

import { useLayoutEffect, useRef } from "react";
import type { NutrientRow } from "@/lib/nutrients";
import { nutrientDescription } from "@/lib/nutrient-descriptions";
import { usePhone } from "../usePhone";
import { ModalOverlay } from "./ModalOverlay";

export function formatAmount(value: number): string {
  if (value > 0 && value < 0.01) return "<0.01";
  return String(Number(value.toFixed(value >= 100 ? 0 : value >= 1 ? 1 : 2)));
}

function FoodShares({ row }: { row: NutrientRow }) {
  const { breakdown, consumed, coverage, info } = row;
  const top = breakdown.slice(0, 10);
  return (
    <>
      {top.length > 0 && (
        <ul className="space-y-2" aria-label={`Foods contributing ${info.name}`}>
          {top.map(({ foodName, amount }) => {
            const share = consumed > 0 ? (amount / consumed) * 100 : 0;
            return (
              <li key={foodName} className="relative flex items-baseline gap-2 pb-1">
                <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{foodName}</span>
                <span className="font-mono tabular-nums">{formatAmount(amount)} {info.unit}</span>
                <span className="w-10 text-right font-mono text-accent tabular-nums">{Math.round(share)}%</span>
                <span
                  aria-hidden="true"
                  className="absolute bottom-0 left-0 h-px bg-accent"
                  style={{ width: `${Math.min(100, share)}%` }}
                />
              </li>
            );
          })}
          {breakdown.length > top.length && <li className="text-text-dim">and {breakdown.length - top.length} more</li>}
        </ul>
      )}
      {!top.length && !coverage && <p className="text-text-dim">No intake logged for this day.</p>}
      {coverage && (
        <p className="text-text-dim [overflow-wrap:anywhere]">
          No value from {coverage.missing} of {coverage.total} {coverage.total === 1 ? "entry" : "entries"}
          {coverage.examples.length > 0 && `, including ${coverage.examples.join(", ")}`}.
          {coverage.missing < coverage.total && " Totals and shares use reported values only."}
        </p>
      )}
    </>
  );
}

/** Anchored to its row, outside the list flow. A click pins the card,
 *  adds its controls and moves focus inside for keyboard users. */
export function NutrientDetails({ id, row, pinned, loggedWater, onClose, onEdit }: {
  id: string;
  row: NutrientRow;
  pinned: boolean;
  loggedWater: boolean;
  onClose: (restoreFocus: boolean) => void;
  onEdit: () => void;
}) {
  const card = useRef<HTMLDivElement>(null);
  const sheet = usePhone() && pinned;
  const { info, coverage } = row;
  const unknown = coverage && coverage.missing === coverage.total;

  useLayoutEffect(() => {
    if (sheet) return;
    const panel = card.current!;
    const anchor = panel.parentElement!;
    const tile = anchor.closest<HTMLElement>("[data-nutrient-tile]");
    const place = () => {
      const bounds = anchor.getBoundingClientRect();
      // The sticky diary tile scrolls independently. Fit the popup inside
      // its visible area, including when the anchor is in the second column.
      const rect = tile?.getBoundingClientRect();
      const minLeft = Math.max(12, rect?.left ?? 0);
      const right = Math.min(window.innerWidth - 12, rect && tile ? rect.left + tile.clientWidth : window.innerWidth);
      panel.style.maxWidth = `${right - minLeft}px`;
      const left = Math.min(bounds.left, right - panel.offsetWidth);
      panel.style.left = `${Math.max(minLeft, left) - bounds.left}px`;
      const below = Math.min(window.innerHeight - 12, rect?.bottom ?? window.innerHeight) - bounds.bottom;
      const above = bounds.top - Math.max(12, rect?.top ?? 0);
      const flip = panel.scrollHeight > below && above > below;
      panel.style.top = flip ? "auto" : "100%";
      panel.style.bottom = flip ? "100%" : "auto";
      panel.style.maxHeight = `${Math.max(100, flip ? above : below)}px`;
    };
    place();
    if (pinned) panel.focus({ preventScroll: true });
    window.addEventListener("resize", place);
    return () => window.removeEventListener("resize", place);
  }, [pinned, row, sheet]);

  useLayoutEffect(() => {
    if (sheet) return;
    const anchor = card.current!.parentElement!;
    const outside = (event: Event) => {
      if (!anchor.contains(event.target as Node)) onClose(false);
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose(pinned);
    };
    document.addEventListener("pointerdown", outside);
    document.addEventListener("focusin", outside);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("focusin", outside);
      document.removeEventListener("keydown", escape);
    };
  }, [pinned, onClose, sheet]);

  const content = (
    <>
      <div className={sheet ? "grid gap-1 pr-13" : "flex items-center justify-between gap-2"}>
        <strong className={sheet ? "text-lg" : "text-sm text-accent"}>{info.name}</strong>
        <span className="font-mono tabular-nums">
          {unknown ? "No data" : formatAmount(row.consumed)}
          {info.rda != null && ` / ${formatAmount(info.rda)}`} {info.unit}
        </span>
        {pinned && !sheet && <button type="button" aria-label="Close details" className="size-7 cursor-pointer text-lg" onClick={() => onClose(true)}>×</button>}
      </div>
      {loggedWater
        ? <p className="text-text-dim">From the water log. Edit its target in the diary.</p>
        : <FoodShares row={row} />}
      {pinned && !loggedWater && (
        <p className="border-t border-border pt-3 leading-relaxed text-text-dim">{nutrientDescription(info.id)}</p>
      )}
      {!loggedWater && (
        <div className="flex flex-wrap items-center gap-3 text-text-dim">
          {info.rda != null && <span>Target {formatAmount(info.rda)} {info.unit}</span>}
          {info.ul != null && <span className={row.overUl ? "text-red-400" : ""}>Upper limit {formatAmount(info.ul)} {info.unit}</span>}
          {info.rda == null && info.ul == null && <span>No target set</span>}
          {row.customTarget && <span>Your target</span>}
          {pinned && <button type="button" onClick={onEdit} className={`ml-auto cursor-pointer ${sheet ? "py-3" : "py-1"} text-accent underline`}>Change target</button>}
        </div>
      )}
    </>
  );
  if (sheet) return (
    <ModalOverlay onClose={() => onClose(true)} label={info.name}>
      <div id={id} className="space-y-4 text-sm">{content}</div>
    </ModalOverlay>
  );
  return (
    <div
      ref={card}
      id={id}
      role={pinned ? "dialog" : "tooltip"}
      aria-label={pinned ? info.name : undefined}
      tabIndex={pinned ? -1 : undefined}
      className="absolute z-50 w-96 max-w-[calc(100vw-1.5rem)] space-y-3 overflow-y-auto rounded-xl border border-border bg-surface p-4 text-xs shadow-xl focus-visible:outline-accent"
    >
      {content}
    </div>
  );
}
