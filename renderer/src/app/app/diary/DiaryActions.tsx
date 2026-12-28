"use client";

import {
  useContext,
  useEffect,
  useId,
  useOptimistic,
  useRef,
  useState,
  useSyncExternalStore,
  useTransition,
} from "react";
import { flushSync } from "react-dom";
import { useRouter } from "next/navigation";
import Link from "next/link";
import { localDiary } from "../installed/mode";
import {
  deleteDiaryEntry,
  updateDiaryEntryServing,
  moveDiaryEntry,
  setWaterTotal,
  deleteActivity,
  logWeight,
  logBodyFat,
  logSleep,
  deleteWeight,
  deleteBodyFat,
  deleteSleep,
  saveNote,
  clonePreviousDay,
  copyPreviousDay,
  copyDayToToday,
  cloneDayToToday,
  clearDay,
  addDailyMeal,
  deleteDailyMeal,
  renameDailyMeal,
} from "./actions";
import { setSetting } from "../settings/actions";
import { alertIfFailed, changedElsewhere } from "./action-result";
import { limitError } from "./limits";
import { LIMITS, numberHint, readNumber, within } from "@/lib/numbers";
import { dayLabel } from "@/lib/trends/series";
import { attempt, useSaveOnce, useUnsaved, useWhenRead } from "@/lib/unsaved";
import { NumberInput } from "../NumberInput";
import { usePhone } from "../usePhone";
import { useSavedNumber, type From } from "../useSavedNumber";
import { MealPicker } from "./FoodPortion";
import { FoodSearchModal, UnitPicker } from "./FoodSearchModal";
import sheet from "./FoodSheets.module.css";
import { RowSelection } from "./RowSelection";
import { ActivitySearchModal } from "./ActivitySearchModal";
import type { ActivityDraft, OptimisticActivity } from "./CustomActivity";
import activityStyles from "./ActivitiesSection.module.css";
import overview from "./DayOverview.module.css";
import { DiaryIcon } from "./DiaryIcon";
import { ModalOverlay } from "./ModalOverlay";
import { SleepFields } from "./SleepFields";
import {
  fetchPortions,
  formatGrams,
  gramsInputValue,
  loggedAmount,
  validAmount,
  portionGrams,
  portionLabel,
  type Portion,
} from "./portions";

/** The local diary takes one more argument: what the change was made from. */
type Save = (...args: unknown[]) => Promise<unknown>;

// ── Add Food Button ────────────────────────────────────────────────

export function AddFoodButton({
  date,
  meals,
}: {
  date: string;
  meals: string[];
}) {
  const [open, setOpen] = useState(false);
  const phone = usePhone();
  const selection = useContext(RowSelection);
  const [meal, setMeal] = useState<string>();
  return (
    <>
      <button
        type="button"
        data-add-food=""
        onClick={() => {
          setMeal(selection?.loggingMeal?.());
          setOpen(true);
        }}
        className="inline-flex items-center px-3 h-8 rounded-md border border-accent/70 bg-accent/10 text-accent text-sm hover:bg-accent/20 transition"
      >
        {phone ? <><DiaryIcon name="plus" />Add Food</> : "+ Add food"}
      </button>
      {open && (
        <FoodSearchModal
          date={date}
          meals={meals}
          defaultMeal={meal}
          onClose={() => setOpen(false)}
        />
      )}
    </>
  );
}

/** Small "+" button next to a meal name that opens the food search
 *  modal with that meal pre-selected. */
export function AddToMealButton({
  date,
  meals,
  meal,
  empty = false,
}: {
  date: string;
  meals: string[];
  meal: string;
  empty?: boolean;
}) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button
        type="button"
        onClick={() => setOpen(true)}
        title={`Add food to ${meal}`}
        aria-label={empty ? `Log first food in ${meal}` : `Add food to ${meal}`}
        className={empty
          ? "text-xs leading-7 text-text-dim hover:text-accent hover:underline"
          : "inline-flex items-center justify-center w-7 h-7 rounded text-text-dim hover:text-accent hover:bg-accent/10 transition leading-none text-base"}
      >
        {empty ? "Nothing logged. Add food…" : "+"}
      </button>
      {open && (
        <FoodSearchModal
          date={date}
          meals={meals}
          defaultMeal={meal}
          onClose={() => setOpen(false)}
        />
      )}
    </>
  );
}

// ── Entry Actions (delete + edit serving) ──────────────────────────

/**
 * Editable form for a diary entry. Shown inline when `open` is true.
 * Has qty/grams inputs, meal-switch buttons, Save / Cancel / Delete.
 *
 * Uncontrolled fallback: if `open` and `onOpenChange` are not supplied,
 * the component manages its own toggle and shows compact Edit/Delete
 * buttons in the closed state. This preserves callers that were using
 * the simpler API.
 */
export function EntryActions({
  entryId,
  foodId,
  currentGrams,
  currentQty,
  currentUnit,
  perServing,
  currentMeal,
  allMeals,
  open: openProp,
  onOpenChange,
  onMoving,
}: {
  entryId: string;
  foodId?: number | null;
  currentGrams: number;
  currentQty: number;
  currentUnit?: string | null;
  perServing?: boolean;
  currentMeal?: string;
  allMeals?: string[];
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  onMoving?: (moving: boolean) => void;
}) {
  const [internalOpen, setInternalOpen] = useState(false);
  const open = openProp ?? internalOpen;
  const setOpen = (next: boolean) => {
    if (onOpenChange) onOpenChange(next);
    else setInternalOpen(next);
  };

  // What the form was opened on. It may change elsewhere in the meantime.
  const now = { serving_qty: currentQty, gram_weight: currentGrams, serving_unit: currentUnit ?? null, meal: currentMeal };
  const [opened, setOpened] = useState(now);
  const [replace, setReplace] = useState(false);
  // The saved serving is available immediately, even when the catalog
  // hasn't loaded, no longer has this portion or the food is custom.
  const logged = loggedAmount(opened.gram_weight, opened.serving_qty, opened.serving_unit);
  const [qty, setQty] = useState(logged.qty.toString());
  // Keep exact weights through display-only unit conversions. Editing the
  // displayed number makes it authoritative again.
  const [convertedGrams, setConvertedGrams] = useState<number | null>(null);
  const [catalog, setCatalog] = useState<Portion[]>([]);
  const portions = logged.portion
    ? [logged.portion, ...catalog.filter((p) => portionLabel(p) !== logged.portion?.desc)]
    : catalog;
  // -1 = grams (qty input is in grams directly)
  const [portionIdx, setPortionIdx] = useState(logged.portion ? 0 : -1);
  const [isPending, startTransition] = useTransition();
  const router = useRouter();

  // Reset inputs when a different entry opens. React's blessed pattern
  // for resetting derived state on prop change is to track the previous
  // value in state — avoids the cascading-render effect smell.
  const [prevEntryId, setPrevEntryId] = useState(entryId);
  if (entryId !== prevEntryId) {
    const next = loggedAmount(currentGrams, currentQty, currentUnit);
    setPrevEntryId(entryId);
    setOpened(now);
    setReplace(false);
    setCatalog([]);
    setPortionIdx(next.portion ? 0 : -1);
    setQty(next.qty.toString());
    setConvertedGrams(null);
  }

  // Fetch available portions once the modal opens.
  useEffect(() => {
    if (!open || !foodId || (foodId < 0 && !localDiary)) return;
    let cancelled = false;
    (async () => {
      const p = await fetchPortions(foodId);
      if (cancelled) return;
      setCatalog(p.filter((pt) => portionGrams(pt) > 0));
    })();
    return () => {
      cancelled = true;
    };
  }, [open, foodId, entryId]);

  const unitGrams = portionIdx === -1 ? 1 : portionGrams(portions[portionIdx] ?? {});
  const qtyNum = convertedGrams == null ? readNumber(qty) || 0 : convertedGrams / unitGrams;
  const computedGrams = convertedGrams ?? qtyNum * unitGrams;
  const valid = validAmount(qtyNum, computedGrams);
  const edited = convertedGrams !== null || qty !== logged.qty.toString() ||
    portionIdx !== (logged.portion ? 0 : -1);
  const from = localDiary && !replace && { seen: opened };
  const serving = {
    serving_qty: qtyNum,
    gram_weight: computedGrams,
    serving_unit: portionIdx === -1 ? "g" : portionLabel(portions[portionIdx]),
    ...from,
  };
  function saved(result: unknown) {
    if (alertIfFailed(result)) {
      // Said once. Saving the same again replaces it.
      if (changedElsewhere(result)) setReplace(true);
      return false;
    }
    setOpen(false);
    return true;
  }

  function handlePortionChange(idx: number) {
    // When switching units, keep the gram weight constant by recomputing
    // qty in the new unit — "1 cup = 240g" becomes "240 g" when switching
    // to grams, and vice versa.
    const currentGramsValue = computedGrams || currentGrams;
    setConvertedGrams(currentGramsValue);
    setPortionIdx(idx);
    if (idx === -1) {
      setQty(gramsInputValue(currentGramsValue) === "0" ? String(currentGramsValue) : gramsInputValue(currentGramsValue));
    } else {
      const g = portionGrams(portions[idx] ?? {});
      if (g > 0) {
        const newQty = currentGramsValue / g;
        const display = newQty >= 1 ? newQty.toFixed(2).replace(/\.?0+$/, "") : newQty.toFixed(3);
        setQty(Number(display) ? display : String(newQty));
      }
    }
  }

  function handleDelete() {
    startTransition(async () => {
      alertIfFailed(await deleteDiaryEntry(entryId));
      setOpen(false);
      router.refresh();
    });
  }

  const moveTo = useRef<string | null>(null);
  const quantity = useRef<HTMLInputElement>(null);
  const save = useSaveOnce(open && edited, async () => {
    const meal = moveTo.current;
    if (!valid) return false;
    if (localDiary && !edited && !meal) return saved(null);
    const move = moveDiaryEntry as Save;
    if (meal) onMoving?.(true);
    return attempt(startTransition, async () => saved(await (
      !meal ? updateDiaryEntryServing({ id: entryId, ...serving })
        : (localDiary ? move(entryId, meal, edited ? serving : { ...from }) : move(entryId, meal))
          .finally(() => onMoving?.(false))
    )), router.refresh);
  }, () => quantity.current);

  function handleMove(meal: string) {
    if (meal === currentMeal || !valid) return;
    moveTo.current = meal;
    void save().finally(() => { moveTo.current = null; });
  }

  const phone = usePhone();
  if (open) {
    const amount = (
      <>
        <div className="grid grid-cols-2 gap-2 items-end">
          <div className="min-w-0">
            <span className="block text-[10px] text-text-faint font-mono mb-1">
              Quantity
            </span>
            <NumberInput
              ref={quantity}
              value={qty}
              aria-label="Quantity"
              aria-invalid={!valid}
              onChange={(e) => { setConvertedGrams(null); setQty(e.target.value); }}
              className="w-full rounded border border-border bg-surface/40 px-2 py-1 text-sm text-foreground focus:outline-none focus:border-accent"
              step="any"
              min="0"
            />
          </div>
          <div className="min-w-0">
            <span className="block text-[10px] text-text-faint font-mono mb-1">
              Unit
            </span>
            <UnitPicker
              portionIdx={portionIdx}
              portions={portions}
              onChange={handlePortionChange}
              weighed={!perServing}
              compact
            />
          </div>
        </div>
        {!valid ? (
          <div role="alert" className="text-xs text-red-400">
            {numberHint(qty) || "Enter an amount above zero and no more than 100,000 g."}
          </div>
        ) : portionIdx !== -1 && !perServing && (
          <div className="text-xs font-mono text-text-dim -mt-2">
            = {formatGrams(computedGrams)} g
          </div>
        )}
      </>
    );
    if (phone) return (
      <>
        <div data-sheet-body="" className={sheet.logged}>
          {amount}
          {allMeals && allMeals.length > 1 && (
            <MealPicker meals={allMeals} meal={currentMeal ?? ""} onPick={handleMove} disabled={isPending} />
          )}
        </div>
        <div data-sheet-foot="">
          <button type="button" data-sheet-action="" onClick={handleDelete} disabled={isPending}>Delete</button>
          <button type="button" data-sheet-action="main" onClick={() => void save()} disabled={isPending || !valid}>
            {isPending ? "…" : "Save"}
          </button>
        </div>
      </>
    );
    return (
      <div className="flex flex-col gap-4 px-4 py-4">
        {amount}
        {allMeals && allMeals.length > 1 && (
          <div className="flex flex-wrap items-center gap-1">
            <span className="text-[10px] text-text-faint font-mono mr-1">
              Meal:
            </span>
            {allMeals.map((m) => (
              <button
                key={m}
                type="button"
                onClick={() => handleMove(m)}
                disabled={isPending || m === currentMeal}
                className={`text-[11px] px-2 py-0.5 rounded border transition ${
                  m === currentMeal
                    ? "border-accent text-accent cursor-default"
                    : "border-border text-text-dim hover:text-accent hover:border-accent disabled:opacity-40"
                }`}
              >
                {m}
              </button>
            ))}
          </div>
        )}
        <div className="flex items-center gap-3 pt-1">
          <button
            type="button"
            onClick={() => void save()}
            disabled={isPending || !valid}
            className="text-xs px-3 py-1 rounded bg-accent text-background font-semibold hover:brightness-110 disabled:opacity-40"
          >
            {isPending ? "..." : "Save"}
          </button>
          <button
            type="button"
            onClick={() => setOpen(false)}
            className="text-xs text-text-dim hover:text-foreground"
          >
            Cancel
          </button>
          <button
            type="button"
            onClick={handleDelete}
            disabled={isPending}
            className="ml-auto text-xs text-text-dim hover:text-red-400 disabled:opacity-40"
          >
            {isPending ? "..." : "Delete"}
          </button>
        </div>
      </div>
    );
  }

  // Uncontrolled fallback: hover buttons (used by older callers).
  if (openProp === undefined) {
    return (
      <div className="flex items-center gap-2 opacity-0 group-hover:opacity-100 transition">
        <button
          type="button"
          onClick={() => setOpen(true)}
          className="text-xs text-text-dim hover:text-foreground"
        >
          Edit
        </button>
        <button
          type="button"
          onClick={handleDelete}
          disabled={isPending}
          className="text-xs text-text-dim hover:text-red-400 disabled:opacity-40"
        >
          {isPending ? "..." : "Delete"}
        </button>
      </div>
    );
  }

  // Controlled + closed: render nothing — caller draws its own row.
  return null;
}

// ── Water Controls ─────────────────────────────────────────────────

/**
 * Continuous water slider styled to match the calorie progress bar.
 * - Drag the bar to set an arbitrary total (snapped to 50ml).
 * - Tick marks at every 250ml serve as visual "cup" references.
 * - Click anywhere on the bar to jump to that amount.
 * - The target (denominator) is clickable — opens an inline editor
 *   that writes to app_settings[water_target_ml], the same key the
 *   TUI reads.
 */
const CUP_ML = 250;
const SNAP_ML = 50;
const OVER_SCALE = 1.5; // slider reaches 150% of target
const FOLD_WATER_KEY = "nutriterm.diary.water.folded";

function subscribeWaterFold(update: () => void) {
  window.addEventListener("storage", update);
  return () => window.removeEventListener("storage", update);
}

function readWaterFold() {
  try {
    return window.localStorage.getItem(FOLD_WATER_KEY) === "1";
  } catch {
    return false;
  }
}

export function WaterControls({
  date,
  currentMl,
  targetMl,
}: {
  date: string;
  currentMl: number;
  targetMl: number;
}) {
  const router = useRouter();
  const [isPending, startTransition] = useTransition();
  const controlsId = useId();
  const [unsaved, setUnsaved] = useState<{ changes: number[]; date: string }>();
  // Render expanded on the server and on the first hydration pass.
  // An explicit toggle still works if storage is blocked.
  const storedFold = useSyncExternalStore(subscribeWaterFold, readWaterFold, () => false);
  const [localFold, setLocalFold] = useState<boolean | null>(null);
  const folded = localFold ?? storedFold;
  const [dragMl, setDragMl] = useState<number | null>(null);
  const pointer = useRef<number | null>(null);
  const trackRef = useRef<HTMLDivElement>(null);

  // A pending pour belongs only to its write. Once the transition
  // settles, all later refreshes must show the latest server total.
  const [optimisticMl, addPour] = useOptimistic(currentMl, (ml, pour: { date: string; change: number }) =>
    pour.date === date ? Math.max(0, ml + pour.change) : ml);
  const displayMl = dragMl ?? optimisticMl;
  // The local diary saves the change, so quick pours can follow each other.
  const busy = isPending && !localDiary;
  // A day already over the limit stays, and can only go down.
  const dayLimit = localDiary ? LIMITS.waterDayMl[1] : 1_000_000;
  const maxMl = Math.max(optimisticMl, Math.min(dayLimit,
    Math.ceil(Math.max(targetMl * OVER_SCALE, optimisticMl + CUP_ML) / CUP_ML) * CUP_ML));
  const pct = Math.min(100, (displayMl / maxMl) * 100);
  const goalPct = Math.min(100, (targetMl / maxMl) * 100);

  function cancelDrag() {
    pointer.current = null;
    setDragMl(null);
  }

  function toggleFold() {
    cancelDrag();
    setLocalFold(!folded);
    try {
      window.localStorage.setItem(FOLD_WATER_KEY, folded ? "0" : "1");
    } catch {
      // The in-memory choice still applies for this view.
    }
  }

  function pour(change: number) {
    const next = Math.max(0, optimisticMl + change);
    return attempt(startTransition, async () => {
      addPour({ date, change });
      try {
        const save = setWaterTotal as Save;
        if (!alertIfFailed(await (localDiary ? save(date, next, change) : save(date, next)))) return true;
      } catch {
        alertIfFailed({ error: "Couldn’t save your water total. Please try again." });
      }
      setUnsaved(was => ({ changes: [...(was?.date === date ? was.changes : []), change], date }));
      return false;
    }, router.refresh);
  }

  const failed = unsaved?.date === date ? unsaved.changes : [];
  const retryButton = useRef<HTMLButtonElement>(null);
  const retry = useUnsaved(localDiary && failed.length > 0, async () => {
    setUnsaved(undefined);
    let saved = true;
    // One by one, as they were poured: one of them may have been saved
    // without an answer, and asking again for the same is safe.
    for (const change of failed) if (!await pour(change)) saved = false;
    return saved;
  }, () => retryButton.current);

  function saveTotal(ml: number) {
    const next = Math.max(0, Math.min(maxMl, ml));
    if (busy || next === optimisticMl || pointer.current !== null) return;
    void pour(next - optimisticMl);
  }

  function mlFromClientX(clientX: number): number {
    const rect = trackRef.current?.getBoundingClientRect();
    if (!rect?.width) return optimisticMl;
    const x = Math.max(0, Math.min(rect.width, clientX - rect.left));
    const raw = (x / rect.width) * maxMl;
    return Math.round(raw / SNAP_ML) * SNAP_ML;
  }

  function handlePointerDown(e: React.PointerEvent<HTMLDivElement>) {
    if (busy || e.button !== 0 || pointer.current !== null) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    pointer.current = e.pointerId;
    setDragMl(mlFromClientX(e.clientX));
  }

  function handlePointerUp(e: React.PointerEvent) {
    if (pointer.current !== e.pointerId) return;
    cancelDrag();
    saveTotal(mlFromClientX(e.clientX));
  }

  function handleSliderKey(e: React.KeyboardEvent) {
    if (e.key === "Escape") return cancelDrag();
    const values: Record<string, number> = {
      ArrowLeft: optimisticMl - SNAP_ML, ArrowDown: optimisticMl - SNAP_ML,
      ArrowRight: optimisticMl + SNAP_ML, ArrowUp: optimisticMl + SNAP_ML,
      PageDown: optimisticMl - CUP_ML, PageUp: optimisticMl + CUP_ML,
      Home: 0, End: maxMl,
    };
    if (!Object.hasOwn(values, e.key)) return;
    e.preventDefault();
    saveTotal(values[e.key]);
  }

  const ratio = targetMl > 0 ? displayMl / targetMl * 100 : 0;
  const percent = Math.round(ratio < 100 ? Math.min(ratio, 99) : ratio);
  const counterLabel = folded ? "Show the water counter" : "Hide the water counter";

  return (
    <div className={overview.water}>
      <div className={overview.hydration}>
        <strong><DiaryIcon name="water" size={19} />Water</strong>
        <span>
          <span className="text-foreground">{displayMl / 1000} L</span> /{" "}
          <WaterTargetEditor targetMl={targetMl} />
        </span>
        <span className={overview.percent}>{percent}%</span>
        <button
          type="button"
          aria-expanded={!folded}
          aria-controls={controlsId}
          aria-label={counterLabel}
          title={counterLabel}
          onClick={toggleFold}
          className={overview.fold}
        >
          <DiaryIcon name="right" size={14} />
        </button>
      </div>
      {failed.length > 0 && <button ref={retryButton} type="button" data-unsaved=""
        className="col-span-full text-left text-xs text-accent" disabled={busy}
        onClick={() => void retry()}>Unsaved · Retry {failed.reduce((ml, change) => Math.max(0, ml + change), optimisticMl)} ml</button>}
      <div id={controlsId} hidden={folded} className={overview.counter}>
        <div
          ref={trackRef}
          onPointerDown={handlePointerDown}
          onPointerMove={(e) => {
            if (pointer.current === e.pointerId) setDragMl(mlFromClientX(e.clientX));
          }}
          onPointerUp={handlePointerUp}
          onPointerCancel={(e) => { if (pointer.current === e.pointerId) cancelDrag(); }}
          onLostPointerCapture={(e) => { if (pointer.current === e.pointerId) cancelDrag(); }}
          onKeyDown={handleSliderKey}
          tabIndex={0}
          role="slider"
          aria-disabled={busy}
          aria-valuemin={0}
          aria-valuemax={maxMl}
          aria-valuenow={displayMl}
          aria-valuetext={`${displayMl} ml`}
          aria-label="Water consumed"
          className={overview.slider}
        >
          <div data-meter="" className={overview.track}>
            <div
              className="h-full transition-[width]"
              style={{ width: `${pct}%`, transitionDuration: dragMl === null ? "200ms" : "0ms" }}
            />
            <div
              className="absolute inset-0 opacity-60"
              style={{
                backgroundImage: "linear-gradient(to right, var(--background) 1px, transparent 1px)",
                backgroundSize: `${Math.max(1.5, (CUP_ML / maxMl) * 100)}% 100%`,
              }}
            />
            <div className="absolute inset-y-0 w-px bg-foreground" style={{ left: `${goalPct}%` }} />
          </div>
        </div>
        {[-CUP_ML, CUP_ML].map((delta) => (
          <button
            key={delta}
            type="button"
            disabled={busy || dragMl !== null || (delta < 0 ? !optimisticMl : optimisticMl >= dayLimit)}
            onClick={() => saveTotal(optimisticMl + delta)}
            className={overview.step}
            aria-label={`${delta > 0 ? "+" : "−"}${CUP_ML} ml`}
            title={`${delta > 0 ? "Add" : "Remove"} ${CUP_ML} ml`}
          >
            {delta > 0 ? "+" : "−"}
          </button>
        ))}
      </div>
    </div>
  );
}

/** Inline-editable target. Click the number, type a new value in
 *  liters, Enter/blur to save. Persists to app_settings so the TUI
 *  picks up the same value. */
function WaterTargetEditor({ targetMl }: { targetMl: number }) {
  const [failed, setFailed] = useState(false);
  const router = useRouter();
  const [editing, setEditing] = useState(false);
  const [seen, setSeen] = useState<number>();
  const [text, setText] = useState("");
  const [isPending, startTransition] = useTransition();
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (editing) inputRef.current?.select();
  }, [editing]);

  function refuse(error: string) {
    setFailed(true);
    alertIfFailed({ error });
    return false;
  }

  const save = useSaveOnce(editing && text !== String((seen ?? targetMl) / 1000), async () => {
    const liters = text.trim() ? readNumber(text) : NaN;
    if (!localDiary && (liters < 0.5 || liters > 10)) {
      setEditing(false);
      alertIfFailed({ error: "Enter a daily water target between 0.5 and 10 L." });
      return true;
    }
    const ml = Math.round(liters * 1000);
    if (Number.isNaN(liters) || !within(ml, LIMITS.waterTargetMl) || Math.abs(ml / 1000 - liters) > 1e-9) {
      return refuse(numberHint(text) || "Enter a daily water target from 0.001 to 1,000 L, in whole milliliters.");
    }
    if (ml === (seen ?? targetMl)) {
      setEditing(false);
      return true;
    }
    return attempt(startTransition, async () => {
      try {
        const send = setSetting as Save;
        await (localDiary && seen !== undefined
          ? send("water_target_ml", String(ml), { seen: String(seen) }) : send("water_target_ml", String(ml)));
      } catch (error) {
        if (!changedElsewhere(error)) return refuse("Couldn’t save your water target. Please try again.");
        setSeen(undefined);
        return refuse((error as Error).message);
      }
      setEditing(false);
      return true;
    }, router.refresh);
  }, () => inputRef.current);
  const commit = () => void save();

  if (editing) {
    return (
      <span data-unsaved="">
      <NumberInput
        ref={inputRef}
        aria-label="Daily water target in liters"
        step={localDiary ? "0.001" : "0.1"}
        min={localDiary ? "0.001" : "0.5"}
        max={localDiary ? "1000" : "10"}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          if (e.key === "Escape") setEditing(false);
        }}
        disabled={isPending}
        // size= drives the rendered width in ch units, so the
        // underline (border-b) hugs the text instead of stretching
        // across a fixed `w-12` box. Min of 3 keeps single-digit
        // values from collapsing into something un-clickable.
        // field-sizing-content (Tailwind v4 utility, Chrome 123+)
        // is the primary signal; size= is the fallback.
        size={Math.max(text.length, 3)}
        className="inline-block bg-transparent border-b border-accent/50 px-0 py-0 text-xs font-mono focus:outline-none focus:border-accent field-sizing-content min-w-[3ch]"
      />
      {failed && <button type="button" className="ml-1 text-accent" disabled={isPending}
        onMouseDown={e => e.preventDefault()} onClick={commit}>Retry</button>}
      </span>
    );
  }

  return (
    <button
      type="button"
      onClick={() => {
        setFailed(false);
        setSeen(targetMl);
        setText(String(targetMl / 1000));
        setEditing(true);
      }}
      disabled={isPending}
      title="Click to change daily water goal"
      className="underline-offset-2 hover:underline hover:text-foreground transition"
    >
      {targetMl / 1000} L
    </button>
  );
}

// ── Quick Activity Add ─────────────────────────────────────────────

/**
 * Activity entry has two paths:
 *   • Search the catalog (Compendium-derived) → pick → enter
 *     duration → kcal computed from MET × weight × hours.
 *   • Custom entry: type a name + a kcal number directly. Survives
 *     because some activities (e.g. niche workouts, the user's
 *     watch-reported number) aren't in the catalog and forcing
 *     everyone into the catalog flow loses fidelity.
 */
export function QuickActivityAdd({
  date,
  weightKg,
  onOptimisticAdd,
}: {
  date: string;
  weightKg: number | null;
  /** Optional: invoked the moment the user submits, before the
   *  server action lands, so a parent can wrap the row in
   *  useOptimistic. The temporary id is replaced once
   *  router.refresh() pulls the canonical row. */
  onOptimisticAdd?: (row: OptimisticActivity) => void;
}) {
  const [mode, setMode] = useState<"closed" | "custom" | "search">("closed");
  const [draft, setDraft] = useState<ActivityDraft>({ name: "", kcal: "" });
  const phone = usePhone();

  // The entry buttons stay mounted under the dialog so it can hand
  // focus back to the one that opened it.
  return (
    <>
      <div className={activityStyles.tools}>
        <button
          type="button"
          onClick={() => setMode("search")}
          aria-haspopup="dialog"
        >
          <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none"
            stroke="currentColor" strokeWidth="1.75" strokeLinecap="round">
            {phone ? <path d="M12 5v14M5 12h14" /> : <>
              <circle cx="10.5" cy="10.5" r="6.7" />
              <path d="m16 16 5 5" />
            </>}
          </svg>
          {phone ? "Add Activity" : "Search activities"}
        </button>
        <button
          type="button"
          onClick={() => setMode("custom")}
          aria-haspopup="dialog"
        >
          + Custom
        </button>
      </div>
      {mode !== "closed" && (
        <ActivitySearchModal
          date={date}
          weightKg={weightKg}
          onClose={() => setMode("closed")}
          onOptimisticAdd={onOptimisticAdd}
          draft={draft}
          onDraft={setDraft}
          custom={mode === "custom"}
        />
      )}
    </>
  );
}

// ── Activity Delete Button ─────────────────────────────────────────

export function ActivityDeleteButton({
  id,
  name,
  onOptimisticRemove,
}: {
  id: string;
  name: string;
  /** Optional: called the moment the user taps Delete, before the
   *  server action lands. Lets a parent wrap the row in
   *  useOptimistic so the row vanishes immediately. */
  onOptimisticRemove?: () => void;
}) {
  const [isPending, startTransition] = useTransition();
  const router = useRouter();

  return (
    <button
      type="button"
      aria-label={`Delete activity: ${name}`}
      onClick={() => {
        // Run the optimistic dispatch + server call + refresh in a
        // single transition so React's useOptimistic doesn't revert
        // to the un-deleted state mid-flight.
        startTransition(async () => {
          if (onOptimisticRemove) onOptimisticRemove();
          alertIfFailed(await deleteActivity(id));
          router.refresh();
        });
      }}
      disabled={isPending}
      className={activityStyles.remove}
    >
      {isPending ? "..." : "×"}
    </button>
  );
}

// ── Inline stat input (big-number display that's also an editor) ───

/**
 * Renders as a large, bold number that's always editable. Commits on
 * blur or Enter — no separate Save/Cancel buttons. Re-syncs with the
 * prop value when the server-rendered value changes (e.g. after a
 * different client commits).
 */
function InlineStatInput({
  value,
  unit,
  step,
  min,
  max,
  decimals,
  previous,
  onSave,
  onClear,
}: {
  value: number | null;
  unit: string;
  step?: string;
  min?: string;
  max?: string;
  decimals?: number;
  previous?: { date: string; value: number };
  onSave: (v: number, ...from: From[]) => Promise<unknown>;
  /**
   * Called when the user erases the field and submits (blur/Enter)
   * on a previously-set value. Mirrors the TUI "erase + Enter clears
   * the day" flow.
   */
  onClear: (...from: From[]) => Promise<unknown>;
}) {
  const format = (v: number) =>
    decimals != null ? v.toFixed(decimals) : String(v);
  const { field, text, failed, pending, commit, type } = useSavedNumber({
    value, format, save: (next, ...from) => next === null ? onClear(...from) : onSave(next, ...from),
  });

  return (
    <div className="flex flex-wrap items-baseline gap-1" data-unsaved={failed || pending ? "" : undefined}>
      <NumberInput
        ref={field}
        aria-label={unit === "kg" ? "Weight in kilograms" : "Body fat percentage"}
        value={text}
        onChange={(e) => type(e.target.value)}
        onBlur={() => void commit()}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
        }}
        placeholder="—"
        step={step}
        min={min}
        max={max}
        className="text-lg font-bold font-mono bg-transparent border-0 p-0 w-14 focus:outline-none focus:text-accent placeholder:text-text-dim"
      />
      <span className="text-[10px] text-text-dim">{unit}</span>
      {previous && <small className="w-full text-xs text-text-dim" data-previous={previous.date}>
        Last {format(previous.value)} {unit} · {dayLabel(previous.date, true)}
      </small>}
      {failed && <button type="button" className="text-xs text-accent" disabled={pending}
        onMouseDown={e => e.preventDefault()} onClick={() => void commit()}>Unsaved · {failed}</button>}
    </div>
  );
}

export function QuickWeightLog({
  date,
  currentWeight,
  readingDate = date,
}: {
  date: string;
  currentWeight: number | null;
  readingDate?: string;
}) {
  return (
    <InlineStatInput
      key={date}
      value={readingDate === date ? currentWeight : null}
      unit="kg"
      step="0.1"
      min="0"
      decimals={1}
      previous={readingDate !== date && currentWeight != null ? { date: readingDate, value: currentWeight } : undefined}
      onSave={(v, from) => logWeight({ date, weight: v, ...from })}
      onClear={(...from) => (deleteWeight as Save)(date, ...from)}
    />
  );
}

export function QuickBodyFatLog({
  date,
  currentBodyFat,
  readingDate = date,
}: {
  date: string;
  currentBodyFat: number | null;
  readingDate?: string;
}) {
  return (
    <InlineStatInput
      key={date}
      value={readingDate === date ? currentBodyFat : null}
      unit="%"
      step="0.1"
      min="0"
      max="100"
      decimals={1}
      previous={readingDate !== date && currentBodyFat != null ? { date: readingDate, value: currentBodyFat } : undefined}
      onSave={(v, from) => logBodyFat({ date, bodyFatPct: v, ...from })}
      onClear={(...from) => (deleteBodyFat as Save)(date, ...from)}
    />
  );
}

export function QuickSleepLog({
  date,
  currentHours,
}: {
  date: string;
  currentHours: number | null;
}) {
  return (
    <SleepFields
      key={date}
      hours={currentHours}
      onSave={(v, ...from) => (logSleep as Save)(date, v, ...from)}
      onClear={(...from) => (deleteSleep as Save)(date, ...from)}
    />
  );
}

// ── Daily Note ────────────────────────────────────────────────────

/** As the diary keeps it. A blank one is no note. */
function storedNote(text: string) {
  const note = text.replace(/[\v\f\x85]/g, "\n");
  return note.trim() ? note : null;
}

export function DailyNote({
  date,
  currentNote,
}: {
  date: string;
  currentNote: string | null;
}) {
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState("");
  // The note as it was when opened. `replace` once told it has changed.
  const [opened, setOpened] = useState<string | null>(null);
  const [replace, setReplace] = useState(false);
  // What the diary holds since, for a save that had to wait for another.
  const seen = useRef<string | null>(null);
  const kept = useRef<Promise<boolean>>(undefined);
  const original = useRef("");
  const cancelled = useRef(false);
  const [failed, setFailed] = useState(false);
  // useOptimistic keeps the rendered note in sync with the user's
  // most recent save the instant they click Save — the server call
  // completes in the background and router.refresh() reconciles to
  // the canonical row a moment later.
  const [optimisticNote, setOptimisticNote] = useOptimistic<
    string | null,
    string
  >(currentNote, (_prev, next) => storedNote(next));
  const [pending, startTransition] = useTransition();
  const router = useRouter();
  const field = useRef<HTMLTextAreaElement>(null);

  // A phone can end a page it has put away without asking. Save then, but
  // leave the note open: its user may only be looking something up.
  const [, startKeeping] = useTransition();
  useEffect(() => {
    if (!window.nutritermWeb || !editing || pending || replace || !text.trim() || text === (opened ?? "")) return;
    const hidden = () => {
      if (!document.hidden || !window.matchMedia?.("(pointer: coarse)").matches) return;
      const before = kept.current;
      kept.current = attempt(startKeeping, async () => {
        setOptimisticNote(text);
        await before;
        // Nobody is looking. A refusal is told when the user saves.
        const result = await (saveNote as Save)(date, text, { seen: seen.current });
        if ((result as { error?: string }).error) return false;
        seen.current = storedNote(text);
        setOpened(text);
        setFailed(false);
        return true;
      }, router.refresh);
    };
    document.addEventListener("visibilitychange", hidden);
    return () => document.removeEventListener("visibilitychange", hidden);
  });

  const save = useSaveOnce(editing && text !== (opened ?? ""), async () => {
    await kept.current;
    const checked = localDiary && (!replace || cancelled.current);
    if (checked && text === (seen.current ?? "")) {
      setEditing(false);
      return true;
    }
    if (alertIfFailed({ error: limitError("Daily note", text, currentNote ?? "") })) return false;
    const next = text;
    if (!localDiary) setEditing(false);
    return attempt(startTransition, async () => {
      setOptimisticNote(next);
      const send = saveNote as Save;
      const result = await (checked ? send(date, next, { seen: seen.current }) : send(date, next));
      // Cancel leaves what another program has written since.
      const left = cancelled.current && changedElsewhere(result);
      if (!left && alertIfFailed(result)) {
        if (changedElsewhere(result)) setReplace(true);
        setFailed(true);
        setEditing(true);
        return false;
      }
      setEditing(false);
      setFailed(false);
      return true;
    }, router.refresh);
  }, () => field.current);

  function cancel() {
    if (!kept.current) return setEditing(false);
    // The note from before goes back over the one saved while away.
    cancelled.current = true;
    flushSync(() => setText(original.current));
    void save();
  }

  if (!editing) {
    return (
      <button
        type="button"
        onClick={() => {
          setText(optimisticNote ?? "");
          setOpened(optimisticNote);
          seen.current = optimisticNote;
          original.current = optimisticNote ?? "";
          kept.current = undefined;
          cancelled.current = false;
          setReplace(false);
          setFailed(false);
          setEditing(true);
        }}
        className="text-xs text-text-dim hover:text-accent text-left"
      >
        {optimisticNote ? optimisticNote : "Add note"}
      </button>
    );
  }

  return (
    <div className="flex items-start gap-2">
      <textarea
        ref={field}
        aria-label="Daily note"
        readOnly={pending}
        value={text}
        onChange={(e) => {
          cancelled.current = false;
          setText(e.target.value);
        }}
        rows={2}
        className="min-w-0 flex-1 rounded border border-border bg-surface/40 px-2 py-1 text-xs text-foreground placeholder:text-text-dim focus:outline-none focus:border-accent resize-none"
        placeholder="Day note..."
        autoFocus
      />
      <div className="flex flex-col gap-1">
        <button
          type="button"
          onClick={() => void save()}
          disabled={pending}
          className="text-xs text-accent hover:underline"
        >
          {failed ? "Retry" : "Save"}
        </button>
        <button
          type="button"
          onClick={cancel}
          disabled={pending}
          className="text-xs text-text-dim hover:underline"
        >
          Cancel
        </button>
      </div>
    </div>
  );
}

// ── Day Actions Menu ──────────────────────────────────────────────

export function DayActionsMenu({ date, revision }: { date: string; revision?: string }) {
  const [open, setOpen] = useState(false);
  const [isPending, startTransition] = useTransition();
  // Three destructive day-action flows now route through the same
  // confirm-modal pattern: "Clone previous day", "Clone this day to
  // today", and "Clear day" (soft-deletes today's diary entries,
  // activities, and custom meal slots). Encode them as a tagged
  // target so one dialog UI handles each variant with its own text.
  // `clear` doesn't carry a source date; the previous in-place
  // "tap again to confirm" pattern lived on the same button which
  // made it easy to miss-click past.
  const [cloneTarget, setCloneTarget] = useState<
    | { kind: "prev" }
    | { kind: "this-to-today"; sourceDate: string }
    | { kind: "clear" }
    | null
  >(null);
  const router = useRouter();
  const phone = usePhone();
  const menuRef = useRef<HTMLDivElement>(null);
  const menuButtonRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!open) return;
    function handleClick(e: MouseEvent) {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    }
    document.addEventListener("mousedown", handleClick);
    return () => document.removeEventListener("mousedown", handleClick);
  }, [open]);

  // The day about to be replaced, as it was when the question opened.
  const seen = useRef<string | Promise<string | undefined>>(undefined);
  const ask = useWhenRead((target: NonNullable<typeof cloneTarget>) => {
    setCloneTarget(target);
    // Today may not have been on screen yet.
    if (localDiary) seen.current = target.kind !== "this-to-today" ? revision
      : fetch(`/api/diary/day?date=${localToday()}`).then(res => res.json()).then(day => day.revision, () => "");
  });

  function openConfirmDialog(target: NonNullable<typeof cloneTarget>) {
    // Pop the menu shut so the modal isn't fighting with the kebab
    // dropdown for focus/click. The modal itself is the next
    // step — actual mutation only happens on confirm. The item that
    // was clicked leaves with the menu, so focus goes back to the
    // menu button first: that's where the dialog returns it on close.
    menuButtonRef.current?.focus();
    setOpen(false);
    ask(target);
  }

  function openClonePrevDialog() {
    openConfirmDialog({ kind: "prev" });
  }

  function openCloneThisToTodayDialog() {
    openConfirmDialog({ kind: "this-to-today", sourceDate: date });
  }

  function openClearDayDialog() {
    openConfirmDialog({ kind: "clear" });
  }

  function confirmClone() {
    if (!cloneTarget) return;
    const target = cloneTarget;
    startTransition(async () => {
      // Branch the mutation by kind. Each variant ends in
      // `setCloneTarget(null)` + an appropriate revalidation:
      //   • prev          → router.refresh (already on today)
      //   • this-to-today → push to today so the cloned content shows
      //   • clear         → router.refresh (the soft-deletes land
      //                     into today)
      const from = localDiary ? [{ seen: await seen.current }] : [];
      const failed = alertIfFailed(await (
        target.kind === "clear" ? (clearDay as Save)(date, ...from)
          : target.kind === "prev" ? (clonePreviousDay as Save)(date, ...from)
            : (cloneDayToToday as Save)(target.sourceDate, localToday(), ...from)
      ));
      setCloneTarget(null);
      if (target.kind === "this-to-today" && !failed) {
        router.push(`/app/diary?date=${localToday()}`);
      } else {
        router.refresh();
      }
    });
  }

  function handleCopyPrev() {
    // Non-destructive — appends yesterday's entries on top of whatever
    // is already on today. No confirm step.
    startTransition(async () => {
      const result = await copyPreviousDay(date);
      if ("error" in result && result.error) {
        alertIfFailed(result);
      }
      setOpen(false);
      router.refresh();
    });
  }

  function handleCopyToToday() {
    const today = localToday();
    startTransition(async () => {
      const result = await copyDayToToday(date, today);
      if ("error" in result && result.error) {
        alertIfFailed(result);
      } else {
        setOpen(false);
        router.push(`/app/diary?date=${today}`);
      }
    });
  }

  const todayStr = localToday();
  const isToday = date === todayStr;

  return (
    <div className="relative" ref={menuRef}>
      <button
        ref={menuButtonRef}
        type="button"
        onClick={() => {
          setOpen((prev) => !prev);
        }}
        className="inline-flex items-center justify-center gap-2 px-3 h-8 rounded-md border border-border text-foreground hover:bg-surface transition text-sm"
        aria-label={phone ? undefined : "Day actions"}
        aria-expanded={open}
        title="Day actions"
      >
        {phone
          ? <><DiaryIcon name="copy" />Copy, Clone or Clear Day</>
          : <>Day <span aria-hidden="true">⌄</span></>}
      </button>
      {open && (
        <div className="absolute right-0 top-full mt-1 z-20 min-w-[14rem] rounded-md border border-border bg-surface py-1 shadow-lg">
          {/* Day actions */}
          <div className="px-3 py-1 text-[10px] font-mono text-text-faint uppercase tracking-wider">
            Day
          </div>
          <button
            type="button"
            onClick={openClonePrevDialog}
            disabled={isPending}
            className="block w-full text-left px-3 py-1.5 text-xs text-text-dim hover:text-red-400 hover:bg-surface/60 transition disabled:opacity-40"
            title="Replace the selected day's entries with the previous day's"
          >
            {isPending ? "..." : "Clone previous day (replace)"}
          </button>
          <button
            type="button"
            onClick={handleCopyPrev}
            disabled={isPending}
            className="block w-full text-left px-3 py-1.5 text-xs text-text-dim hover:text-accent hover:bg-surface/60 transition disabled:opacity-40"
            title="Append the previous day's entries to the selected day"
          >
            {isPending ? "..." : "Copy previous day"}
          </button>
          {!isToday && (
            <button
              type="button"
              onClick={handleCopyToToday}
              disabled={isPending}
              className="block w-full text-left px-3 py-1.5 text-xs text-text-dim hover:text-accent hover:bg-surface/60 transition disabled:opacity-40"
            >
              {isPending ? "..." : "Copy this day to today"}
            </button>
          )}
          {!isToday && (
            <button
              type="button"
              onClick={openCloneThisToTodayDialog}
              disabled={isPending}
              className="block w-full text-left px-3 py-1.5 text-xs text-text-dim hover:text-red-400 hover:bg-surface/60 transition disabled:opacity-40"
              title="Replace today's entries with the viewed day's (opens confirm dialog)"
            >
              {isPending ? "..." : "Clone this day to today (replace)"}
            </button>
          )}
          <button
            type="button"
            onClick={openClearDayDialog}
            disabled={isPending}
            className="block w-full text-left px-3 py-1.5 text-xs text-text-dim hover:text-red-400 hover:bg-surface/60 transition disabled:opacity-40"
            title="Clear the selected day's entries"
          >
            {isPending ? "..." : "Clear day"}
          </button>

          {!localDiary && (
          <div className="border-t border-border/40 mt-1 pt-1">
            <div className="px-3 py-1 text-[10px] font-mono text-text-faint uppercase tracking-wider">
              Export CSV
            </div>
            {(
              [
                [isToday ? "Today" : date, date, date],
                ["Last 7 days", daysAgo(date, 6), date],
                ["Last 30 days", daysAgo(date, 29), date],
                ["All time", "2020-01-01", date],
              ] as const
            ).map(([label, from, to]) => (
              <a
                key={label}
                href={`/api/export/csv?from=${from}&to=${to}`}
                target="_blank"
                rel="noopener noreferrer"
                onClick={() => setOpen(false)}
                className="block px-3 py-1.5 text-xs text-text-dim hover:text-accent hover:bg-surface/60 transition"
              >
                {label}
              </a>
            ))}
          </div>
          )}

          {/* Settings shortcut */}
          <div className="border-t border-border/40 mt-1 pt-1">
            <Link
              href="/app/settings"
              prefetch={false}
              onClick={() => setOpen(false)}
              className="block px-3 py-1.5 text-xs text-text-dim hover:text-accent hover:bg-surface/60 transition"
            >
              Settings…
            </Link>
          </div>
        </div>
      )}
      {cloneTarget && (
        <ModalOverlay
          onClose={() => !isPending && setCloneTarget(null)}
          labelledBy="clone-confirm-title"
          className="w-full max-w-sm"
        >
          <h2
            id="clone-confirm-title"
            className="text-lg font-bold mb-2"
          >
            {cloneTarget.kind === "prev"
              ? "Clone previous day?"
              : cloneTarget.kind === "this-to-today"
                ? "Clone this day to today?"
                : "Clear day?"}
          </h2>
          <p className="text-sm text-text-dim mb-5">
            {cloneTarget.kind === "prev"
              ? `Replace the food, activities and meal slots on ${date} with those from ${daysAgo(date, 1)}? This removes existing entries for ${date}.`
              : cloneTarget.kind === "this-to-today"
                ? `Replace today's food, activities and meal slots with those from ${cloneTarget.sourceDate}? This removes existing entries for today.`
                : `Remove all food, activities and custom meal slots for ${date}?`}
          </p>
          <div className="flex justify-end gap-2">
            <button
              type="button"
              onClick={() => setCloneTarget(null)}
              disabled={isPending}
              className="rounded-md border border-border px-3 py-1.5 text-sm hover:bg-surface/60 transition disabled:opacity-40"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={confirmClone}
              disabled={isPending}
              className="rounded-md bg-red-500 px-3 py-1.5 text-sm text-white font-semibold hover:opacity-90 transition disabled:opacity-40"
            >
              {isPending
                ? cloneTarget.kind === "clear"
                  ? "Clearing…"
                  : "Cloning…"
                : cloneTarget.kind === "clear"
                  ? "Clear day"
                  : "Clone (replace)"}
            </button>
          </div>
        </ModalOverlay>
      )}
    </div>
  );
}

function daysAgo(dateStr: string, n: number): string {
  const d = new Date(dateStr + "T00:00:00");
  d.setDate(d.getDate() - n);
  return fmtLocal(d);
}

function localToday(): string {
  return fmtLocal(new Date());
}

function fmtLocal(d: Date): string {
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

// ── Add Meal Button ───────────────────────────────────────────────

/**
 * Click-to-edit meal header. Renders as the existing styled `<h2>`
 * until clicked, then swaps in an inline input. Enter commits, Esc
 * cancels, blur commits (matching the AddMealButton pattern).
 * Diary entries that referenced the old name follow the rename via
 * the renameDailyMeal action.
 */
export function MealNameEditor({
  date,
  meal,
}: {
  date: string;
  meal: string;
}) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(meal);
  const [error, setError] = useState<string | null>(null);
  const [isPending, startTransition] = useTransition();
  const router = useRouter();
  const inputRef = useRef<HTMLInputElement>(null);

  // Local optimistic name — what we *want* the display to be while
  // the server round-trip is in flight. Held until the `meal` prop
  // catches up (next router.refresh re-render delivers the renamed
  // row from daily_meals), then cleared by the useEffect below.
  //
  // Implemented as local state instead of useOptimistic because
  // useOptimistic snaps back the moment the transition's async
  // function returns — but router.refresh() is fire-and-forget, so
  // the transition ends BEFORE the prop actually updates, leaving
  // a window where the old name flashes back on screen.
  const [pendingName, setPendingName] = useState<string | null>(null);
  const displayedName = pendingName ?? meal;

  // Clear the pending state once the server's data catches up so a
  // subsequent rename starts from the real prop. Also covers the
  // case where another surface (mobile/TUI) renames the meal —
  // the prop changes, we drop our stale pending if it no longer
  // matches.
  useEffect(() => {
    if (pendingName !== null && meal === pendingName) {
      setPendingName(null);
    }
  }, [meal, pendingName]);

  useEffect(() => {
    if (editing) {
      // Pre-select the entire text so a user typing replaces it
      // instead of appending — much faster for "Lunch → Brunch"
      // style edits which are most renames.
      inputRef.current?.focus();
      inputRef.current?.select();
    }
  }, [editing]);

  function start() {
    setDraft(displayedName);
    setError(null);
    setEditing(true);
  }

  function cancel() {
    setEditing(false);
    setDraft(displayedName);
    setError(null);
  }

  // Counts as unsaved until the server has answered, so a refused rename
  // is still on screen to be corrected.
  const typed = draft.trim();
  const save = useSaveOnce(isPending || (editing && Boolean(typed) && typed !== displayedName), async () => {
    const trimmed = typed;
    // Empty input or unchanged → silently bail. Matching name is a
    // common autocomplete artifact and shouldn't surface as an error.
    if (!trimmed || trimmed === displayedName) {
      cancel();
      return true;
    }
    // Capture the current name at commit time — `meal` prop could
    // shift mid-transition if another surface renamed too, but the
    // server rename is keyed off whatever the user actually saw.
    const fromName = displayedName;
    const invalid = limitError("Meal name", trimmed, fromName);
    if (invalid) {
      setError(invalid);
      return false;
    }
    // Optimistic: show the new name and close the input *before*
    // awaiting the server. The user sees immediate feedback even if
    // the server + router.refresh take a moment.
    setPendingName(trimmed);
    setEditing(false);
    setError(null);
    return attempt(startTransition, async () => {
      const result = await renameDailyMeal({
        date,
        oldName: fromName,
        newName: trimmed,
      });
      if ("error" in result && result.error) {
        // Roll back: drop the pending name so the display reverts to
        // the prop, surface the error, and reopen the input with the
        // rejected draft so the user can fix without retyping.
        setPendingName(null);
        setError(result.error);
        setEditing(true);
        return false;
      }
      return true;
    }, router.refresh);
  }, () => inputRef.current);
  const commit = () => void save();

  if (!editing) {
    return (
      <button
        type="button"
        onClick={start}
        className="text-sm font-mono text-text-dim uppercase tracking-wider hover:text-foreground transition cursor-text px-1 -mx-1 rounded"
        title="Click to rename"
        aria-label={`Rename ${displayedName}`}
      >
        {displayedName}
      </button>
    );
  }

  // Width tracks draft length so the input visually matches what the
  // displayed meal name was. The `+ 3` budget covers: ~1ch for the
  // text-cursor at the end, ~1ch for the input's left+right padding
  // (0.375rem each ≈ 0.75ch), and ~1ch for cumulative
  // tracking-wider letter spacing (uppercase mono + 0.05em adds
  // ≈ 0.05ch per char, so N chars draw ≈ 1.05N ch wide). Previously
  // sat at +2 and the last visible character clipped against the
  // right border. Floored so the box doesn't collapse if the user
  // clears it.
  const widthCh = Math.min(40, Math.max(draft.length + 3, 6));

  return (
    <span className="inline-flex items-center gap-2">
      <input
        ref={inputRef}
        type="text"
        value={draft}
        data-unsaved=""
        onChange={(e) => {
          setDraft(e.target.value);
          if (error) setError(null);
        }}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            commit();
          } else if (e.key === "Escape") {
            e.preventDefault();
            cancel();
          }
        }}
        disabled={isPending}
        style={{ width: `${widthCh}ch` }}
        className="text-sm font-mono uppercase tracking-wider rounded border border-border bg-surface/40 px-1.5 py-0.5 focus:outline-none focus:border-accent disabled:opacity-50"
      />
      {error && (
        <span role="alert" className="text-xs text-red-400">
          {error}
        </span>
      )}
    </span>
  );
}

/**
 * Small × button next to each meal's macro totals that soft-deletes
 * the meal. Disabled (with explanatory title) when the meal still has
 * entries — TUI parity: refuses to delete and the user has to clear
 * entries first.
 *
 * Two-step click confirmation rather than a `window.confirm()` dialog
 * — keeps the interaction inline + accessible. First click switches
 * the button into "Tap again to confirm" state; click anywhere else
 * (or wait ~3s) to cancel.
 */
export function DeleteMealButton({
  date,
  meal,
  entryCount: count,
  revision,
}: {
  date: string;
  meal: string;
  entryCount: number;
  revision?: string;
}) {
  // The question is about the meal as it was when asked.
  const [asked, setAsked] = useState<{ entryCount: number; revision?: string } | null>(null);
  const [isPending, startTransition] = useTransition();
  const [error, setError] = useState<string | null>(null);
  const router = useRouter();
  const titleId = useId();
  const entryCount = asked?.entryCount ?? count;
  const cascade = entryCount > 0;
  const ask = useWhenRead(() => setAsked({ entryCount: count, revision }));

  function confirmDelete() {
    startTransition(async () => {
      const result = await deleteDailyMeal(date, meal, { cascade, ...(localDiary && { seen: asked?.revision }) });
      setAsked(null);
      setError("error" in result && result.error ? result.error : null);
      router.refresh();
    });
  }

  return (
    <span className="inline-flex items-center gap-2">
      <button
        type="button"
        onClick={() => ask()}
        disabled={isPending}
        aria-label={`Delete meal ${meal}`}
        title={`Delete ${meal} (opens confirm dialog)`}
        className="px-1.5 py-1 text-xs rounded text-text-faint hover:text-red-400 transition disabled:opacity-40"
      >
        ×
      </button>
      {error && (
        <span role="alert" className="text-xs text-red-400">
          {error}
        </span>
      )}
      {asked && (
        <ModalOverlay
          onClose={() => !isPending && setAsked(null)}
          labelledBy={titleId}
          className="w-full max-w-sm"
        >
          <h2
            id={titleId}
            className="text-lg font-bold mb-2"
          >
            Delete meal “{meal}”?
          </h2>
          <p className="text-sm text-text-dim mb-5">
            {cascade
              ? `This removes the “${meal}” section from ${date} and also deletes the ${entryCount} ${
                  entryCount === 1 ? "entry" : "entries"
                } logged under it. You can re-add the meal later, but the entries will need to be re-logged.`
              : `This removes the “${meal}” section from ${date}. It currently has no entries. You can add the meal again later.`}
          </p>
          <div className="flex justify-end gap-2">
            <button
              type="button"
              onClick={() => setAsked(null)}
              disabled={isPending}
              className="rounded-md border border-border px-3 py-1.5 text-sm hover:bg-surface/60 transition disabled:opacity-40"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={confirmDelete}
              disabled={isPending}
              className="rounded-md bg-red-500 px-3 py-1.5 text-sm text-white font-semibold hover:opacity-90 transition disabled:opacity-40"
            >
              {isPending
                ? "Deleting…"
                : cascade
                ? `Delete meal + ${entryCount} ${
                    entryCount === 1 ? "entry" : "entries"
                  }`
                : "Delete meal"}
            </button>
          </div>
        </ModalOverlay>
      )}
    </span>
  );
}

export function AddMealButton({ date }: { date: string }) {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [isPending, startTransition] = useTransition();
  const router = useRouter();
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) inputRef.current?.focus();
  }, [open]);

  const save = useSaveOnce(open && Boolean(name.trim()), async () => {
    const trimmed = name.trim();
    if (!trimmed) {
      setOpen(false);
      return true;
    }
    const invalid = limitError("Meal name", trimmed);
    if (invalid) {
      setError(invalid);
      return false;
    }
    return attempt(startTransition, async () => {
      const result = await addDailyMeal(date, trimmed);
      if ("error" in result && result.error) {
        setError(result.error);
        return false;
      }
      setName("");
      setError(null);
      setOpen(false);
      return true;
    }, router.refresh);
  }, () => inputRef.current);

  if (!open) {
    return (
      <button
        type="button"
        onClick={() => setOpen(true)}
        className="text-xs font-mono text-text-dim hover:text-accent transition px-3 py-1.5 rounded border border-dashed border-border hover:border-accent/50"
        data-new-meal=""
      >
        + New meal
      </button>
    );
  }

  return (
    <div className="flex items-center gap-2">
      <input
        ref={inputRef}
        type="text"
        value={name}
        onChange={(e) => {
          setName(e.target.value);
          if (error) setError(null);
        }}
        onBlur={() => void save()}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          if (e.key === "Escape") {
            setName("");
            setError(null);
            setOpen(false);
          }
        }}
        placeholder="Meal name"
        data-unsaved=""
        disabled={isPending}
        className="rounded border border-border bg-surface/40 px-2 py-1 text-sm focus:outline-none focus:border-accent"
      />
      {error && (
        <span role="alert" className="text-xs text-red-400">
          {error}
        </span>
      )}
    </div>
  );
}
