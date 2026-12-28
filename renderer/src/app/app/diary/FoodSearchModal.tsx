"use client";

import { useState, useTransition, useRef, useEffect, useId } from "react";
import { useRouter } from "next/navigation";
import { addDiaryEntry, createCustomFood } from "./actions";
import { getFrequentFoodIds, getFrequentServings } from "./frequent-foods-actions";
import { CreateFoodModal } from "./CreateFoodModal";
import { BarcodeScan, canScan, gtin } from "./Barcode";
import { BarcodeCredit, BarcodeLibrary, type BarcodeProduct } from "./BarcodeLibrary";
import { OnlineFoods, useLibraryFoods, useOnlineFoods, type PackagedFood } from "./PackagedFoods";
import { ReportFoodDialog } from "./ReportFoodDialog";
import { localDiary } from "../installed/mode";
import { numberHint, readNumber } from "@/lib/numbers";
import { formatPrimary } from "../CalendarPicker";
import { NumberInput } from "../NumberInput";
import { touchOnly, usePhone } from "../usePhone";
import { DiaryIcon, mealIcon } from "./DiaryIcon";
import { FoodBreakdown, MealPicker, PortionCard } from "./FoodPortion";
import { ModalOverlay } from "./ModalOverlay";
import { SheetTitle } from "./SheetControls";
import {
  fetchPortions,
  formatGrams,
  loggedAmount,
  validAmount,
  portionGrams,
  portionLabel,
  type Portion,
} from "./portions";
import { QuickEntry } from "./QuickEntry";
import sheet from "./FoodSheets.module.css";

type Serving = {
  serving_qty: number;
  serving_unit: string | null;
  gram_weight: number;
};

type SearchResult = {
  id: number;
  portions?: Portion[];
  previous?: Serving | null;
  default_portion?: Portion | null;
  /** The amounts are for a serving and its weight is unknown. */
  per_serving?: boolean;
  /** Named for what was typed, or the person's own. */
  leads?: boolean;
  /** Saved with the diary once it is logged. */
  packaged?: PackagedFood & { online: boolean };
  description: string;
  brand: string | null;
  source: string;
  kcal: number | null;
  protein: number | null;
  carbs: number | null;
  fat: number | null;
};

type Props = {
  date: string;
  meals: string[];
  defaultMeal?: string;
  onClose: () => void;
};

export function FoodSearchModal({ date, meals, defaultMeal, onClose }: Props) {
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<SearchResult[]>([]);
  const [recentFoods, setRecentFoods] = useState<SearchResult[]>([]);
  const [loadingRecent, setLoadingRecent] = useState(true);
  const [selected, setSelected] = useState<SearchResult | null>(null);
  const [meal, setMeal] = useState(defaultMeal ?? meals[0] ?? "Snacks");
  const [servingQty, setServingQty] = useState("1");
  const [portions, setPortions] = useState<Portion[]>([]);
  // -1 = "grams" (qty input is in grams directly), 0..N-1 = portion index
  const [portionIdx, setPortionIdx] = useState(-1);
  const [searching, setSearching] = useState(false);
  // A failed search, said as such rather than "No foods found".
  const [searchError, setSearchError] = useState<string | null>(null);
  // Keep the modal open after a failed write.
  const [error, setError] = useState<string | null>(null);
  const [quick, setQuick] = useState(false);
  const saving = useRef(false);
  const [showCreateModal, setShowCreateModal] = useState(false);
  const [label, setLabel] = useState<BarcodeProduct>();
  const [showReportModal, setShowReportModal] = useState(false);
  const [isPending, startTransition] = useTransition();
  const router = useRouter();
  const inputRef = useRef<HTMLInputElement>(null);
  const resultsRef = useRef<HTMLDivElement>(null);
  const ignoreEnterUntil = useRef(0);
  const activeSearch = useRef<Promise<Response> | null>(null);
  const titleId = useId();
  const debounceRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const searchRequest = useRef<AbortController | null>(null);
  const pick = useRef<{ edited: boolean } | null>(null);
  const library = useLibraryFoods(query);
  const online = useOnlineFoods(query);
  const [shownFoods, setShownFoods] = useState(10);
  // A phone has a sheet of its own for the number on a package.
  const phone = usePhone();
  const [byCode, setByCode] = useState(false);
  const coding = phone && byCode;

  useEffect(() => () => {
    if (debounceRef.current) clearTimeout(debounceRef.current);
    searchRequest.current?.abort();
    pick.current = null;
  }, []);

  useEffect(() => {
    if (selected || quick) return;
    const field = inputRef.current;
    // Its keyboard would cover the foods, or the button for the camera.
    if (!touchOnly() || (byCode && !canScan())) field?.focus();
    else field?.closest<HTMLElement>("[role=dialog]")?.focus();
  }, [selected, quick, byCode]);

  // Most-logged foods over the last 30 days, ordered by log count.
  useEffect(() => {
    let cancelled = false;

    (async () => {
      try {
        if (localDiary) {
          const foods = await getFrequentServings<SearchResult>();
          if (!cancelled) {
            setRecentFoods(foods);
            setLoadingRecent(false);
          }
          return;
        }
        const topIds = await getFrequentFoodIds(30, 15);
        if (cancelled || topIds.length === 0) {
          if (!cancelled) setLoadingRecent(false);
          return;
        }

        // One round-trip via /api/catalog/foods?ids= instead of N
        // parallel /api/catalog/food/:id calls. The previous fan-out
        // serialised on browser per-host connection limits and made
        // the modal feel sluggish on slower networks — even 15
        // parallel fetches got queued in groups of 6.
        let foods: SearchResult[] = [];
        try {
          const res = await fetch(`/api/catalog/foods?ids=${topIds.join(",")}`);
          if (res.ok) {
            const data = (await res.json()) as {
              foods?: Array<{
                id: number;
                description: string;
                brand: string | null;
                source: string;
                nutrients?: Record<string, number>;
                portions?: Portion[];
              }>;
            };
            // The batched endpoint doesn't guarantee response order,
            // so re-sort to match topIds (so most-frequent stays at
            // the top of the list).
            const byId = new Map(
              (data.foods ?? []).map((f) => [f.id, f] as const),
            );
            foods = topIds
              .map((id) => byId.get(id))
              .filter((f): f is NonNullable<typeof f> => !!f)
              .map((food) => ({
                id: food.id,
                portions: food.portions,
                description: food.description,
                brand: food.brand,
                source: food.source,
                kcal: food.nutrients?.["1008"] ?? null,
                protein: food.nutrients?.["1003"] ?? null,
                carbs: food.nutrients?.["1005"] ?? null,
                fat: food.nutrients?.["1004"] ?? null,
              }));
          }
        } catch {
          // silently fail — frequent foods is a nice-to-have
        }

        if (!cancelled) {
          setRecentFoods(foods);
        }
      } catch {
        // silently fail
      }
      if (!cancelled) setLoadingRecent(false);
    })();

    return () => { cancelled = true; };
  }, []);

  const pendingAction = useRef<"scan" | "first" | "focus" | null>(null);
  function resultButtons() {
    return Array.from(resultsRef.current?.querySelectorAll<HTMLButtonElement>("[data-food-choice]") ?? []);
  }
  useEffect(() => {
    if (pendingAction.current === "focus" && !searching && !loadingRecent) {
      resultButtons()[0]?.focus();
      pendingAction.current = null;
    }
  }, [searching, loadingRecent]);

  // The diary's own matches, down to the last that is named for the words,
  // come before the packaged foods.
  const lead = 1 + results.slice(0, 6).findLastIndex(food => food.leads);
  function chooseFirst() {
    if (!lead && library?.foods.length) handlePackaged(library.foods[0], false);
    else if (results.length) handleSelect(results[0]);
  }
  useEffect(() => {
    if (pendingAction.current !== "first" || searching || (!lead && !library)) return;
    pendingAction.current = null;
    chooseFirst();
  });

  function handleQueryChange(value: string) {
    pendingAction.current = null;
    setQuery(value);
    setShownFoods(10);
    if (debounceRef.current) clearTimeout(debounceRef.current);
    searchRequest.current?.abort();
    setResults([]);
    setSearchError(null);
    const eligible = value.trim().length >= 2;
    setSearching(eligible);
    if (!eligible) return;
    const request = new AbortController();
    searchRequest.current = request;
    async function search() {
      try {
        // Aborting a renderer request cannot stop SQLite once it has begun.
        // Coalesce later keystrokes before crossing the local bridge again.
        if (localDiary && activeSearch.current) {
          await activeSearch.current.catch(() => {});
          if (request.signal.aborted) return;
        }
        const call = fetch(
          `/api/catalog/search?q=${encodeURIComponent(value)}&limit=20`,
          { signal: request.signal },
        );
        if (localDiary) activeSearch.current = call;
        const res = await call;
        if (!res.ok) throw new Error("Search unavailable");
        const data = await res.json();
        if (!request.signal.aborted) {
          setResults(data.results ?? []);
          if (data.results?.length === 1 && pendingAction.current === "scan") handleSelect(data.results[0], true);
        }
      } catch {
        if (!request.signal.aborted) setSearchError(localDiary
          ? "Search unavailable. Try again shortly."
          : "Search is unavailable right now. Try again in a moment.");
      } finally {
        if (!request.signal.aborted) setSearching(false);
      }
    }
    // The local search takes a few milliseconds. Only the network needs a pause.
    if (localDiary) void search();
    else debounceRef.current = setTimeout(search, 250);
  }

  function handlePackaged(food: PackagedFood, online: boolean) {
    const { gtin: code, nutrients, ...rest } = food;
    const hundred = portionLabel(food.default_portion) === "100 g";
    handleSelect({
      ...rest, id: 0, source: "off", portions: [], brand: food.brand || null,
      default_portion: hundred ? null : food.default_portion,
      packaged: { ...food, gtin: code, nutrients, online },
    });
  }

  function handleSelect(food: SearchResult, scanned = false) {
    pendingAction.current = null;
    // Some scanners append both CR and LF, delivered as two Enter presses.
    ignoreEnterUntil.current = scanned ? performance.now() + 400 : 0;
    const previous = food.previous;
    const last = previous && loggedAmount(previous.gram_weight, previous.serving_qty, previous.serving_unit);
    const prior = last ? last.portion : food.default_portion;
    const selection = { edited: !!last };
    pick.current = selection;
    setError(null);
    setSelected(food);
    setPortions(prior ? [prior] : []);
    setPortionIdx(prior ? 0 : -1);
    // A supplement may weigh a fraction of a gram. Never offer 100 g
    // while waiting for its labelled portion.
    const supplement = ["dsld", "supplements"].includes(food.source.toLowerCase());
    setServingQty(last ? String(last.qty) : prior ? "1" : supplement ? "" : "100");
    // Some results already include their portions.
    // A late reply can offer units without overwriting an edited amount.
    (async () => {
      const p = food.portions ?? await fetchPortions(food.id);
      if (pick.current !== selection || p.length === 0) return;
      const units = p.filter((unit) => Number.isFinite(portionGrams(unit)) && portionGrams(unit) > 0);
      // Keep the chosen option stable even if the catalog arrives later or
      // the original serving was named on another client.
      setPortions(prior ? [prior, ...units.filter(unit =>
        portionLabel(unit) !== portionLabel(prior) || Math.abs(portionGrams(unit) - portionGrams(prior)) > 1e-8
      )] : units);
      if (supplement && !prior && !selection.edited && units.length) {
        setPortionIdx(0);
        setServingQty("1");
      }
    })();
  }

  // Effective gram weight for the current qty + unit selection.
  const qtyNum = readNumber(servingQty) || 0;
  const computedGrams =
    portionIdx === -1
      ? qtyNum
      : qtyNum * portionGrams(portions[portionIdx] ?? {});

  const canAdd = validAmount(qtyNum, computedGrams);

  function changeUnit(index: number) {
    if (index === portionIdx) return;
    // Before typing, offer one household serving or 100 g. After typing,
    // changing units should keep the amount of food on the plate.
    if (!pick.current?.edited && !["dsld", "supplements"].includes(selected?.source.toLowerCase() ?? "")) {
      setServingQty(index === -1 ? "100" : "1");
    } else if (canAdd) {
      const scale = index === -1 ? 1 : portionGrams(portions[index]);
      setServingQty(String(Number((computedGrams / scale).toPrecision(12))));
    }
    setPortionIdx(index);
    if (pick.current) pick.current.edited = true;
  }

  function step(up: boolean) {
    const large = portionIdx === -1 || qtyNum >= 100 ? 10 : 1;
    const by = (up ? qtyNum >= large : qtyNum > large) ? large : portionIdx === -1 ? 1 : 0.25;
    const next = Number((qtyNum + (up ? by : -by)).toPrecision(12));
    if (next <= 0) return;
    if (pick.current) pick.current.edited = true;
    setServingQty(String(next));
  }

  const usual = selected?.default_portion;
  const usualIdx = usual ? portions.findIndex(p =>
    portionLabel(p) === portionLabel(usual) && Math.abs(portionGrams(p) - portionGrams(usual)) < 1e-8) : -1;
  function pickUsual() {
    if (pick.current) pick.current.edited = true;
    setPortionIdx(usualIdx);
    setServingQty("1");
  }

  function handleAdd() {
    if (!selected || !canAdd) return;
    const servingUnit =
      portionIdx === -1 ? "g" : portionLabel(portions[portionIdx]);
    log(selected, { serving_qty: qtyNum, serving_unit: servingUnit, gram_weight: computedGrams });
  }

  function log(food: SearchResult, portion: Serving) {
    if (saving.current || !validAmount(portion.serving_qty, portion.gram_weight)) return;
    saving.current = true;
    setError(null);
    startTransition(async () => {
      const { serving_qty, serving_unit, gram_weight } = portion;
      const { packaged } = food;
      const label = packaged && {
        gtin: packaged.gtin,
        description: packaged.description,
        brand: packaged.brand || null,
        nutrients: packaged.nutrients,
        serving_name: portionLabel(packaged.default_portion),
        serving_weight_g: portionGrams(packaged.default_portion),
        logged: { serving_unit, gram_weight },
      };
      const result = label ? await createCustomFood({ date, meal, serving_qty, ...label })
        : await addDiaryEntry({ date, meal, food_id: food.id, serving_qty, serving_unit, gram_weight });
      if ("error" in result && result.error) {
        saving.current = false;
        setError(result.error);
        return;
      }
      router.refresh();
      onClose();
    });
  }

  // Determine which list to show
  const showRecent = query.trim().length < 2;
  const barcode = localDiary && gtin(query) ? query.trim() : "";
  const displayList = showRecent ? recentFoods : results;
  const found = online.answer?.state === "found" ? online.answer.foods : [];
  const total = results.length + (library?.foods.length ?? 0) + found.length;
  const missing = !total && !library?.preparing;
  // "Frequent foods" rather than "Recent foods" — the list is sorted
  // by log count over the last 30 days, not by recency. Matches the
  // TUI's "Frequent" header so users see the same vocabulary.
  const listLabel = showRecent
    ? phone ? "Frequent Foods" : "Frequent foods"
    : searchError ? "Food search" : barcode && !results.length ? "Barcode lookup" : `${total} results`;
  const row = (food: SearchResult) => <FoodRow key={food.id} food={food} onChoose={() => handleSelect(food)} />;
  const packagedRow = (food: PackagedFood) =>
    <FoodRow key={food.gtin} food={food} onChoose={() => handlePackaged(food, false)} />;
  const createFood = () => { pendingAction.current = null; setShowCreateModal(true); };
  const scan = <BarcodeScan onCode={code => {
    handleQueryChange(code);
    pendingAction.current = "scan";
  }} />;
  const mealSelect = (className: string) =>
    <select aria-label="Add to meal" value={meal} onChange={event => setMeal(event.target.value)} className={className}>
      {meals.map(name => <option key={name}>{name}</option>)}
    </select>;

  if (quick) {
    return <QuickEntry date={date} meals={meals} meal={meal} setMeal={setMeal}
      onClose={onClose} back={() => setQuick(false)} />;
  }

  // Create custom food modal
  if (showCreateModal) {
    return (
      <CreateFoodModal
        initialBarcode={label?.code ?? barcode}
        label={label}
        date={date}
        meals={meals}
        defaultMeal={meal}
        onClose={onClose}
      />
    );
  }

  // Search view
  if (!selected) {
    return (
      <ModalOverlay onClose={onClose} labelledBy={titleId} className="w-[590px] max-w-full max-h-[94vh] overflow-y-auto">
        <div data-food-search="" onKeyDown={event => {
          if (event.key === "Enter" && event.repeat) event.preventDefault();
        }}>
          {coding ? (
            <SheetTitle id={titleId} back={() => { handleQueryChange(""); setByCode(false); }}>Barcode</SheetTitle>
          ) : phone ? (
            <SheetTitle id={titleId} icon={mealIcon(meal)}
              over={<>{mealSelect(sheet.pick)}<DiaryIcon name="down" size={14} /></>}>
              Add to {meal}
            </SheetTitle>
          ) : <div className="mb-4 flex flex-wrap items-center gap-2">
            <h2 id={titleId} className="mr-auto text-lg font-bold">Add food</h2>
            <button
              type="button"
              onClick={createFood}
              className="inline-flex items-center gap-1 rounded-md border border-border/60 px-2.5 py-1 text-xs text-accent transition-colors hover:border-accent hover:bg-accent/10"
            >
              <span aria-hidden="true" className="text-sm leading-none">+</span>
              Create custom food
            </button>
            {localDiary && scan}
          </div>}
          <div data-sheet-body="">
          {coding && <label className={sheet.codeLabel} htmlFor={titleId + "search"}>Package number</label>}
          {/* Search input — leading magnifier glyph absolutely positioned
              so it doesn't shove the placeholder around. focus:ring adds
              a soft accent halo on focus for a more polished feel. */}
          <div className={`relative mb-3 ${coding ? sheet.code : sheet.field}`}>
            <span
              aria-hidden="true"
              className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-text-dim"
            >
              <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round">
                <circle cx="10" cy="10" r="7" />
                <path d="m15.5 15.5 5 5" />
              </svg>
            </span>
            <input
              ref={inputRef}
              id={titleId + "search"}
              type="text"
              inputMode={coding ? "numeric" : undefined}
              value={query}
              onChange={(e) => handleQueryChange(e.target.value)}
              onKeyDown={e => {
                if (!localDiary || e.nativeEvent.isComposing) return;
                if (e.key === "ArrowDown") {
                  e.preventDefault();
                  if (searching || (showRecent && loadingRecent)) pendingAction.current = "focus";
                  else resultButtons()[0]?.focus();
                  return;
                }
                if (e.key !== "Enter") return;
                e.preventDefault();
                if (e.repeat || showRecent) return;
                const scan = !!gtin(e.currentTarget.value);
                if (scan) {
                  if (searching) pendingAction.current = "scan";
                  else if (results.length === 1) handleSelect(results[0], true);
                } else if (searching || (!lead && !library)) pendingAction.current = "first";
                else chooseFirst();
              }}
              placeholder={coding ? "UPC, EAN or GTIN" : !localDiary ? "Search 840,000+ foods..."
                : phone ? "Food, brand or barcode" : "Search by food, brand or barcode…"}
              aria-label={coding ? undefined : "Search foods"}
              className="w-full rounded-md border border-border bg-surface/40 pl-9 pr-3 py-2.5 text-sm text-foreground placeholder:text-text-dim focus:outline-none focus:border-accent focus:ring-2 focus:ring-accent/20 transition"
            />
          </div>
          {localDiary && <>
            {coding ? <div className={sheet.scan}>{scan}</div> : phone ? <div className={sheet.links}>
              <button type="button" onClick={() => { handleQueryChange(""); setByCode(true); }}>
                <DiaryIcon name="barcode" size={17} />Barcode
              </button>
              <button type="button" onClick={() => { pendingAction.current = null; setQuick(true); }}>
                <DiaryIcon name="quick" size={17} />Quick Add
              </button>
              <button type="button" onClick={() => {
                onClose();
                document.querySelector<HTMLElement>("[data-library]")?.click();
              }}>
                <DiaryIcon name="library" size={17} />Library
              </button>
            </div> : <div className="flex items-center justify-between flex-wrap gap-2 mb-4 text-sm">
              <label className="inline-flex min-w-0 items-center gap-2 text-text-dim">
                Add to
                {mealSelect("rounded-md border border-border bg-surface text-foreground px-2 py-1.5 max-w-40 min-w-0")}
              </label>
              <button type="button" className="inline-flex items-center gap-1.5 text-accent px-2.5 py-1.5 rounded-md bg-accent/10 hover:bg-accent/20"
                onClick={() => { pendingAction.current = null; setQuick(true); }}>
                <svg aria-hidden="true" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinejoin="round">
                  <path d="M9 1 2 9h5l-1 6 8-9H9z" />
                </svg>
                Quick entry
              </button>
            </div>}
            {error && <p role="alert" className="mb-2 text-sm text-[var(--danger)]">{error}</p>}
          </>}
          {(!coding || query.trim().length >= 8) && <>
          <div hidden={coding && !total} className={`mb-2 flex items-center px-0.5 ${sheet.heading}`}>
            <span className="text-xs font-mono text-text-dim uppercase tracking-wider">
              {searching || (!showRecent && !searchError && !total && !library)
                ? "Searching..."
                : loadingRecent && showRecent
                  ? "Loading frequent..."
                  : listLabel}
              {/* Per-100g indicator visible on every search/recent
                  view. Values on each row (cals / P / C / F) are
                  always per 100 g — the per-serving math kicks in
                  only after the user picks a portion below. Without
                  this hint, the green "150 cals" number is easy to
                  misread as "the calories of one of these foods". */}
              {(showRecent ? displayList.length : total) > 0 && <span className="ml-2 text-text-faint normal-case tracking-normal">
                {localDiary && showRecent
                  ? phone ? "Last portion" : "· last portion"
                  : phone ? "Per 100 g" : "· per 100 g"}
              </span>}
            </span>
          </div>
          <div ref={resultsRef} data-food-results="" data-rows={(showRecent ? displayList.length : total) > 0} onKeyDown={e => {
            if (!localDiary || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
            const options = resultButtons();
            const index = options.indexOf(e.target as HTMLButtonElement);
            if (index < 0) return;
            e.preventDefault();
            if (index === 0 && e.key === "ArrowUp") inputRef.current?.focus();
            else options[index + (e.key === "ArrowUp" ? -1 : 1)]?.focus();
          }} className={`max-h-[56vh] overflow-y-auto space-y-1 pr-1 ${sheet.results} ${
            localDiary && showRecent && recentFoods.length < 5 ? "h-[min(235px,32vh)]" : "h-[380px]"
          }`}>
            {showRecent && localDiary ? recentFoods.map(food => {
              const portion = food.previous;
              if (!portion || !validAmount(portion.serving_qty, portion.gram_weight)) return null;
              const grams = portion.gram_weight;
              const amount = loggedAmount(grams, portion.serving_qty, portion.serving_unit);
              const weight = `${Number(grams.toPrecision(6))} g`;
              const unit = amount.portion && portionLabel(amount.portion);
              const count = !unit || !/^\d/.test(unit) ? `${amount.qty} ` : amount.qty === 1 ? "" : `${amount.qty} × `;
              const label = unit ? `${count}${unit}${unit === "kcal" || food.per_serving ? "" : ` · ${weight}`}` : weight;
              return (
                <div key={food.id} className={`flex gap-2 items-center border-b border-border/60 py-1 ${sheet.frequent}`}>
                  <button data-food-choice="" type="button" disabled={isPending} onClick={() => handleSelect(food)}
                    className="min-w-0 flex-1 text-left px-2 py-1.5 rounded-md hover:text-accent hover:bg-surface-light">
                    <span className="block truncate text-sm">{food.description}</span>
                    <span className="block truncate text-xs text-text-dim">
                      {food.kcal !== null && <span className="text-accent font-mono">{Math.round(food.kcal * grams / 100)} kcal · </span>}
                      {food.brand || "Change portion"}
                    </span>
                  </button>
                  <button type="button" disabled={isPending} onClick={() => log(food, portion)}
                    aria-label={`Repeat ${food.description}, ${label} in ${meal}`}
                    className="font-mono text-xs text-accent rounded-md border border-border hover:border-accent hover:bg-accent/10 min-w-20 px-2 py-2.5">
                    + {label}
                  </button>
                </div>
              );
            }) : showRecent ? recentFoods.map(row) : <>
              {results.slice(0, lead).map(row)}
              {!!library?.foods.length && <section aria-label="Packaged foods" className="space-y-1">
                <ListHeading name="Packaged foods" count={library.foods.length} />
                {library.foods.slice(0, shownFoods).map(packagedRow)}
                {library.foods.length > shownFoods ? <button type="button" data-food-choice=""
                  onClick={event => {
                    // The first of the new rows takes this button's place.
                    const next = resultButtons().indexOf(event.currentTarget);
                    setShownFoods(count => count + 20);
                    requestAnimationFrame(() => resultButtons()[next]?.focus({ preventScroll: true }));
                  }}
                  className="w-full rounded-md px-3 py-2 text-sm text-accent transition-colors hover:bg-accent/10">
                  Show more packaged foods
                </button> : library.limited && <p className="px-3 py-2 text-xs text-text-dim">
                  First {library.foods.length} results. Add a brand to narrow your search.
                </p>}
              </section>}
              {library?.preparing && <p role="status" className="px-3 py-2 text-xs text-text-dim">
                Preparing packaged foods…
              </p>}
              {results.slice(lead).map(row)}
            </>}
            {showRecent && !loadingRecent && recentFoods.length === 0 && (
              <div className="flex items-center justify-center h-full text-sm text-text-dim">
                Start typing to search foods
              </div>
            )}
            {!showRecent && !searching && searchError && (
              <div
                role="alert"
                className="flex items-center justify-center h-full text-sm text-text-dim"
              >
                {searchError}
              </div>
            )}
            {!showRecent && !searching && !searchError && library && (barcode ? !total && (
              <BarcodeLibrary key={barcode} barcode={barcode} onCreate={product => {
                setLabel(product);
                setShowCreateModal(true);
              }} />
            ) : (
              <div className={total ? undefined : "flex flex-col items-center justify-center min-h-full gap-2 py-3 text-center"}>
                {missing && <span role="status" className="text-sm text-text-dim [overflow-wrap:anywhere]">
                  No foods found for &quot;{query}&quot;
                </span>}
                {online.words && <OnlineFoods key={online.words} answer={online.answer} search={online.search}>
                  {found.length > 0 ? <section aria-label="Open Food Facts" className="space-y-1">
                    <ListHeading name="Open Food Facts" count={found.length} />
                    {found.map(food => <FoodRow key={food.gtin} food={food} onChoose={() => handlePackaged(food, true)} />)}
                  </section> : undefined}
                </OnlineFoods>}
                {missing && (!phone || coding) && <button
                  type="button"
                  onClick={() => setShowCreateModal(true)}
                  className="rounded-md border border-accent/40 px-3 py-1.5 text-sm text-accent transition-colors hover:bg-accent/10"
                >
                  <span aria-hidden="true">+ </span>Create a custom food
                </button>}
              </div>
            ))}
          </div>
          </>}
          </div>
          {phone && !coding && <div data-sheet-foot="">
            <button type="button" data-sheet-action="" onClick={createFood}>
              <DiaryIcon name="plus" size={17} />Create Food
            </button>
          </div>}
        </div>
      </ModalOverlay>
    );
  }

  const back = () => {
    pick.current = null;
    setSelected(null);
  };
  const quantity = (className: string) => (
    <NumberInput
      id="qty"
      aria-label={phone ? "Quantity" : undefined}
      autoFocus={localDiary && !touchOnly()}
      onFocus={event => { if (localDiary) event.currentTarget.select(); }}
      onKeyDown={event => {
        if (localDiary && event.key === "Enter" && !event.nativeEvent.isComposing) {
          event.preventDefault();
          if (!event.repeat && performance.now() >= ignoreEnterUntil.current) handleAdd();
        }
      }}
      step="any"
      min="0"
      aria-invalid={servingQty !== "" && !canAdd}
      data-long={servingQty.length > 5}
      value={servingQty}
      onChange={(e) => {
        if (pick.current) pick.current.edited = true;
        ignoreEnterUntil.current = 0;
        setServingQty(e.target.value);
      }}
      className={className}
    />
  );
  const unit = <UnitPicker
    portionIdx={portionIdx}
    portions={portions}
    onChange={changeUnit}
    weighed={!selected.per_serving}
  />;
  const weight = !canAdd && servingQty !== "" ? (
    <p role="alert" className="text-xs text-red-400">{numberHint(servingQty) || "Enter an amount above zero and no more than 100,000 g."}</p>
  ) : portionIdx !== -1 && !selected.per_serving && (
    <div className="text-xs font-mono text-text-dim -mt-2">
      = {formatGrams(computedGrams)} g
    </div>
  );

  // Confirm view (food selected, choose meal + serving)
  return (
    <ModalOverlay onClose={onClose} labelledBy={titleId} className="w-[590px] max-w-full max-h-[94vh] overflow-y-auto">
      {!localDiary && showReportModal && (
        <ModalOverlay
          onClose={() => setShowReportModal(false)}
          label="Report a problem"
        >
          <ReportFoodDialog
            foodId={selected.id > 0 ? selected.id : null}
            foodRemoteId={null}
            foodLabel={
              selected.brand
                ? `${selected.description} — ${selected.brand}`
                : selected.description
            }
            onClose={() => setShowReportModal(false)}
          />
        </ModalOverlay>
      )}
      <div>
        {phone ? (
          <SheetTitle id={titleId} back={back}
            note={[selected.brand, meal, formatPrimary(date)].filter(Boolean).join(" · ")}>
            {selected.description}
          </SheetTitle>
        ) : <div className="mb-4 border-b border-border/40 pb-3">
          <div className="flex items-start justify-between gap-3">
            <h2 id={titleId} className="text-lg font-bold leading-snug">
              {selected.description}
            </h2>
            {!localDiary && (
            <button
              type="button"
              onClick={() => setShowReportModal(true)}
              className="shrink-0 rounded-md border border-transparent px-2 py-0.5 text-xs text-text-dim transition-colors hover:border-border/50 hover:text-accent"
              title="Report a problem with this food"
            >
              Report
            </button>
            )}
          </div>
          {selected.brand && (
            <p className="text-xs text-text-dim mt-1">{selected.brand}</p>
          )}
          {selected.packaged && <BarcodeCredit online={selected.packaged.online} />}
        </div>}
        <div data-sheet-body="">

        {error && (
          <div
            role="alert"
            className="mb-3 text-xs text-red-400 bg-red-400/10 border border-red-400/20 rounded-md px-3 py-2"
          >
            {error}
          </div>
        )}

        <div className="space-y-4">
          <div>
            <label className={`block text-xs font-mono text-text-dim uppercase tracking-wider mb-1 ${sheet.label}`}>
              Meal
            </label>
            <MealPicker meals={meals} meal={meal} onPick={setMeal} />
          </div>

          {phone ? <>
            <PortionCard food={selected} grams={canAdd ? computedGrams : 0} unit={unit}
              amount={<>{quantity("")}{portionIdx === -1 && "g"}</>}
              onStep={step} usual={usual && usualIdx >= 0 ? portionLabel(usual) : undefined} onUsual={pickUsual}>
              {weight}
            </PortionCard>
            <FoodBreakdown id={selected.id} nutrients={selected.packaged?.nutrients} grams={canAdd ? computedGrams : 0} />
            {selected.packaged && <BarcodeCredit online={selected.packaged.online} />}
            {!localDiary && <button type="button" className={sheet.report} onClick={() => setShowReportModal(true)}>
              Report a problem
            </button>}
          </> : <>
          <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,2fr)] gap-3">
            <div>
              <label
                htmlFor="qty"
                className="block text-xs font-mono text-text-dim uppercase tracking-wider mb-1"
              >
                Quantity
              </label>
              {quantity("w-full rounded-md border border-border bg-surface/40 px-3 py-2 text-sm text-foreground focus:outline-none focus:border-accent focus:ring-2 focus:ring-accent/20 transition")}
            </div>
            <div>
              <label
                htmlFor="unit"
                className="block text-xs font-mono text-text-dim uppercase tracking-wider mb-1"
              >
                Unit
              </label>
              {unit}
            </div>
          </div>
          {weight}

          {/* Live macro preview */}
          {[selected.kcal, selected.protein, selected.carbs, selected.fat].some((v) => v !== null) && (
            <div className="flex gap-4 text-xs font-mono text-text-dim border-t border-border/50 pt-3">
              {selected.kcal !== null && (
                <span>
                  <span className="text-accent font-semibold">
                    {Math.round((selected.kcal * computedGrams) / 100)}
                  </span>{" "}
                  kcal
                </span>
              )}
              {selected.protein !== null && (
                <span>
                  {Math.round((selected.protein * computedGrams) / 100)}P
                </span>
              )}
              {selected.carbs !== null && (
                <span>
                  {Math.round((selected.carbs * computedGrams) / 100)}C
                </span>
              )}
              {selected.fat !== null && (
                <span>
                  {Math.round((selected.fat * computedGrams) / 100)}F
                </span>
              )}
            </div>
          )}

          <div className="flex gap-3 pt-2">
            <button
              type="button"
              onClick={back}
              className="flex-1 px-4 py-2 rounded-md border border-border text-sm text-text-dim transition-colors duration-150 hover:border-border/80 hover:bg-surface-light hover:text-foreground"
            >
              Back
            </button>
            <button
              type="button"
              onClick={handleAdd}
              disabled={isPending || !canAdd}
              className="flex-1 px-4 py-2 rounded-md bg-accent text-background text-sm font-semibold transition-all duration-150 hover:brightness-110 hover:shadow-lg hover:shadow-accent/20 disabled:opacity-40 disabled:hover:brightness-100 disabled:hover:shadow-none"
            >
              {isPending ? "Adding..." : "Add to diary"}
            </button>
          </div>
          </>}
        </div>
        </div>
        {phone && <div data-sheet-foot="">
          <button type="button" data-sheet-action="main" onClick={handleAdd} disabled={isPending || !canAdd}>
            {isPending ? "Adding…" : "Add to diary"}
          </button>
        </div>}
      </div>
    </ModalOverlay>
  );
}

function ListHeading({ name, count }: { name: string; count: number }) {
  return <h3 className="px-0.5 pb-1 pt-3 text-xs font-mono uppercase tracking-wider text-text-dim">
    {name} <span className="text-text-faint">{count}</span>
  </h3>;
}

function FoodRow({ food, onChoose }: {
  food: Pick<SearchResult, "description" | "brand" | "per_serving" | "kcal" | "protein" | "carbs" | "fat">;
  onChoose: () => void;
}) {
  return (
    <button
      data-food-choice=""
      data-food-row=""
      type="button"
      onClick={onChoose}
      // `group` lets the chevron + name color shift react to
      // the row hover. border-l-2 transparent→accent gives a
      // "lift" without layout shift. Stronger bg on hover
      // (surface, not surface/60) makes the affordance pop.
      className={`group flex w-full cursor-pointer items-center gap-3 rounded-md border border-transparent border-l-2 px-3 py-2.5 text-left transition-colors duration-150 hover:border-border/40 hover:border-l-accent hover:bg-surface ${sheet.food}`}
    >
      <div className="min-w-0 flex-1">
        <div className="text-sm truncate transition-colors group-hover:text-accent">
          {food.description}
        </div>
        {food.brand && (
          <div className="text-xs text-text-dim truncate mt-0.5">
            {food.brand}
          </div>
        )}
      </div>
      {food.per_serving && <span className="shrink-0 text-xs text-text-faint">per serving</span>}
      <div data-food-macros="" className="shrink-0 flex items-center gap-1 text-xs font-mono text-text-dim">
        <span className="w-16 text-right text-accent">
          {food.kcal !== null ? `${Math.round(food.kcal)} kcal` : "\u2014"}
        </span>
        <span className="w-8 text-right">
          {food.protein !== null ? `${Math.round(food.protein)}P` : ""}
        </span>
        <span className="w-8 text-right">
          {food.carbs !== null ? `${Math.round(food.carbs)}C` : ""}
        </span>
        <span className="w-8 text-right">
          {food.fat !== null ? `${Math.round(food.fat)}F` : ""}
        </span>
      </div>
      {/* Chevron telegraphs "click to open"; invisible until
          hover so the row reads flat by default. */}
      <span
        aria-hidden="true"
        className="shrink-0 text-base text-text-dim opacity-0 transition-opacity group-hover:opacity-100 group-hover:text-accent"
      >
        ›
      </span>
    </button>
  );
}

/** Themed dropdown — replaces native <select> because native <option>
 *  lists render with OS-default (light) backgrounds in some browsers
 *  even when color-scheme is set to dark. */
export function UnitPicker({
  portionIdx,
  portions,
  onChange,
  weighed = true,
  compact,
}: {
  portionIdx: number;
  portions: Portion[];
  onChange: (idx: number) => void;
  /** Whether an amount can be given in grams. */
  weighed?: boolean;
  compact?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!open) return;
    function handleClick(e: MouseEvent) {
      if (ref.current && !ref.current.contains(e.target as Node)) {
        setOpen(false);
      }
    }
    // Escape closes the open list first, not the dialog around it:
    // listen in the capture phase, ahead of the dialog's own handler,
    // and mark the key as used (ModalOverlay skips a handled Escape).
    function handleKey(e: KeyboardEvent) {
      if (e.key !== "Escape") return;
      e.preventDefault();
      // The option that had focus is about to unmount.
      if (ref.current?.contains(document.activeElement)) {
        buttonRef.current?.focus();
      }
      setOpen(false);
    }
    document.addEventListener("mousedown", handleClick);
    document.addEventListener("keydown", handleKey, true);
    return () => {
      document.removeEventListener("mousedown", handleClick);
      document.removeEventListener("keydown", handleKey, true);
    };
  }, [open]);

  const currentLabel =
    portionIdx === -1
      ? "grams"
      : portions[portionIdx]
        ? portionLabel(portions[portionIdx])
        : "grams";

  function handleSelect(idx: number) {
    onChange(idx);
    setOpen(false);
  }

  return (
    <div ref={ref} className="relative">
      <button
        ref={buttonRef}
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-haspopup="listbox"
        aria-expanded={open}
        className={`w-full rounded border border-border bg-surface/40 text-sm text-foreground focus:outline-none focus:border-accent focus:ring-2 focus:ring-accent/20 flex items-center justify-between hover:border-accent/60 hover:bg-surface/60 transition-colors duration-150 ${
          compact ? "px-2 py-1" : "px-3 py-2 rounded-md"
        }`}
      >
        <span className="truncate">{currentLabel}</span>
        <span className="text-text-dim ml-2 text-[10px]">▼</span>
      </button>
      {open && (
        <div
          role="listbox"
          className="absolute z-20 top-full left-0 right-0 mt-1 rounded-md border border-border bg-surface shadow-xl max-h-60 overflow-y-auto py-1"
        >
          {weighed && <UnitOption
            label="grams"
            selected={portionIdx === -1}
            onClick={() => handleSelect(-1)}
          />}
          {portions.map((p, i) => (
            <UnitOption
              key={i}
              label={portionLabel(p)}
              selected={portionIdx === i}
              onClick={() => handleSelect(i)}
            />
          ))}
        </div>
      )}
    </div>
  );
}

function UnitOption({
  label,
  selected,
  onClick,
}: {
  label: string;
  selected: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      role="option"
      aria-selected={selected}
      onClick={onClick}
      className={`w-full text-left px-3 py-1.5 text-sm transition ${
        selected
          ? "text-accent font-semibold bg-accent/10"
          : "text-foreground hover:bg-accent/10"
      }`}
    >
      {label}
    </button>
  );
}
