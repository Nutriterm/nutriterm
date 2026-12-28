"use client";

import { useEffect, useId, useRef, type Dispatch, type SetStateAction } from "react";
import { NID, type NutrientRow } from "@/lib/nutrients";
import { NutrientDetails, formatAmount } from "../diary/NutrientTooltips";
import { dispatchOpenNutrientTargetEditor } from "./NutrientTargetEditor";
import { dispatchOpenCalorieTargetPrompt } from "../CalorieTargetPrompt";
import { usePhone } from "../usePhone";
import styles from "./NutrientRowDisplay.module.css";

// One pop-up for the panel, so moving across adjacent rows never
// replaces a pinned breakdown or stacks hover cards on top of it.
export type Detail = { id: string; pinned: boolean } | null;

export function nutrientStatus(row: NutrientRow) {
  if (row.overUl) return "over";
  if (row.pct === null) return null;
  return row.pct >= 100 ? "met" : "under";
}

const colors = {
  under: { text: "text-amber-200", fill: "bg-amber-200" },
  met: { text: "text-[var(--good)]", fill: "bg-[var(--good)]" },
  over: { text: "text-red-400", fill: "bg-red-500" },
};

export function NutrientRowDisplay({ row, compact, detail, setDetail }: {
  row: NutrientRow;
  compact: boolean;
  detail: Detail;
  setDetail: Dispatch<SetStateAction<Detail>>;
}) {
  const { info, consumed, pct, coverage } = row;
  const { id, name, unit, rda, ul } = info;
  const unknown = coverage && coverage.missing === coverage.total;
  const status = nutrientStatus(row);
  const color = status ? colors[status] : null;
  const loggedWater = compact && id === NID.WATER;
  const pinned = !!detail?.pinned;
  const dialogId = useId();
  const phone = usePhone();
  const trigger = useRef<HTMLButtonElement>(null);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  const close = (restoreFocus = false) => {
    window.clearTimeout(timer.current);
    setDetail(null);
    if (restoreFocus) trigger.current?.focus({ preventScroll: true });
  };
  const edit = () => {
    close(true);
    if (id === NID.ENERGY) dispatchOpenCalorieTargetPrompt();
    else dispatchOpenNutrientTargetEditor({ nutrientId: id });
  };
  // A total at 99.9% is still under target.
  const percent = pct === null ? null : Math.round(pct < 100 ? Math.min(99, pct) : pct);
  const limitAt = ul != null && rda != null && rda > 0 ? ul / rda * 100 : null;

  return (
    <div
      className={styles.row}
      data-nutrient-row={id}
      data-status={status ?? "none"}
      data-compact={compact}
      onPointerLeave={() => {
        window.clearTimeout(timer.current);
        if (detail && !pinned) setDetail(null);
      }}
    >
      <button
        type="button"
        ref={trigger}
        className={styles.trigger}
        aria-haspopup="dialog"
        aria-expanded={pinned}
        aria-controls={pinned ? dialogId : undefined}
        aria-describedby={detail && !pinned ? dialogId : undefined}
        onPointerEnter={(event) => {
          if (event.pointerType !== "mouse" || pinned) return;
          window.clearTimeout(timer.current);
          timer.current = window.setTimeout(() => {
            setDetail((current) => current?.pinned ? current : { id, pinned: false });
          }, 350);
        }}
        onClick={() => {
          window.clearTimeout(timer.current);
          setDetail(pinned ? null : { id, pinned: true });
        }}
      >
        <span className={styles.line}>
          <span className={styles.name}>
            {!compact && (
              <svg aria-hidden="true" width="12" height="12" viewBox="0 0 12 12"
                fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
                <path d="m4 2 4 4-4 4" />
              </svg>
            )}
            <span>
              {name}
              {row.customTarget && <span className="text-accent" aria-label="custom target"> *</span>}
              {ul != null && !row.overUl && <span className={styles.limit}> UL {formatAmount(ul)}</span>}
            </span>
          </span>
          {unknown ? (
            <span className={styles.missing}>
              <span data-nutrient-amount="">No data</span>
              {rda != null && <span data-nutrient-target="">Target {formatAmount(rda)} {unit}</span>}
            </span>
          ) : (
            <>
              <span data-nutrient-amount="">
                {formatAmount(consumed)}
                {coverage && <span aria-label="partial total" className="text-text-dim">+?</span>}
              </span>
              <span data-nutrient-unit="" className={styles.unit}>{unit}</span>
              <span data-nutrient-target="" className={styles.target}>
                {rda != null && <><span aria-hidden="true">/</span><span className="sr-only">Target </span>{formatAmount(rda)}</>}
              </span>
            </>
          )}
          <span data-nutrient-percent="" className={color?.text}>
            {percent === null ? <span aria-hidden="true" className="text-text-dim">—</span> : percent + "%"}
          </span>
        </span>
        {pct === null ? (
          // A guide leaves the empty meter for a measured 0%.
          <span data-nutrient-guide="" aria-hidden="true" className={styles.guide} />
        ) : (
          <span data-meter="" aria-hidden="true" className={styles.meter}>
            <span className={`block h-full ${color?.fill}`} style={{ width: `${Math.min(100, Math.max(0, pct))}%` }} />
            {limitAt != null && limitAt >= 0 && limitAt <= 100 && (
              <span className={styles.tick} style={{ left: `${limitAt}%` }} />
            )}
          </span>
        )}
        {row.overUl && (
          <span className={styles.warning}>
            {phone ? "Over limit" : "Over the upper limit"}{ul != null && ` (${formatAmount(ul)} ${unit})`}
          </span>
        )}
      </button>
      {!loggedWater && (
        <button
          type="button"
          aria-label={!compact && id === NID.ENERGY ? "Open calorie-target settings" : `Edit RDA/UL for ${name}`}
          title={`Edit target for ${name}`}
          className={styles.edit}
          onClick={edit}
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" aria-hidden="true">
            <path d="M4 15 16 3a2 2 0 0 1 3 0l2 2a2 2 0 0 1 0 3L9 20l-6 1zM14 5l5 5" />
          </svg>
        </button>
      )}
      {detail && (
        <NutrientDetails
          id={dialogId}
          row={row}
          pinned={pinned}
          loggedWater={loggedWater}
          onClose={close}
          onEdit={edit}
        />
      )}
    </div>
  );
}
