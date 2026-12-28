"use client";

import { useId, useState, useTransition } from "react";
import { useRouter } from "next/navigation";
import { numberError, readNumber } from "@/lib/numbers";
import { NumberInput } from "../NumberInput";
import { touchOnly, usePhone } from "../usePhone";
import { createCustomFood } from "./actions";
import { MealPicker } from "./FoodPortion";
import { limitError } from "./limits";
import { ModalOverlay } from "./ModalOverlay";
import { validAmount } from "./portions";
import { SheetTitle } from "./SheetControls";
import sheet from "./FoodSheets.module.css";
import { localDiary } from "../installed/mode";
import { gtin } from "./Barcode";
import { BarcodeCredit, labelValue, type BarcodeProduct } from "./BarcodeLibrary";

type Props = {
  date: string;
  meals: string[];
  defaultMeal?: string;
  initialBarcode?: string;
  label?: BarcodeProduct;
  onClose: () => void;
};

const NUTRIENT_FIELDS = [
  { id: "1008", label: "Calories", unit: "kcal", step: "1" },
  { id: "1003", label: "Protein", unit: "g", step: "0.1" },
  { id: "1004", label: "Fat", unit: "g", step: "0.1" },
  { id: "1258", label: "Sat. fat", unit: "g", step: "0.1" },
  { id: "1005", label: "Carbs", unit: "g", step: "0.1" },
  { id: "1079", label: "Fiber", unit: "g", step: "0.1" },
  { id: "2000", label: "Sugar", unit: "g", step: "0.1" },
  { id: "1093", label: "Sodium", unit: "mg", step: "1" },
] as const;

export function CreateFoodModal({ date, meals, defaultMeal, onClose, initialBarcode = "", label }: Props) {
  const review = !!label && Object.keys(label.nutrients).length > 0;
  // A drink's label is per 100 ml. Like the drinks in the catalog, 1 ml counts as 1 g.
  const ml = label?.per === "ml";
  const [barcode, setBarcode] = useState(initialBarcode);
  const [name, setName] = useState(label?.name ?? "");
  const [brand, setBrand] = useState(label?.brand ?? "");
  const [servingName, setServingName] = useState("");
  const [servingWeight, setServingWeight] = useState(labelValue(label?.serving ?? 100));
  const [servingQty, setServingQty] = useState("1");
  const [meal, setMeal] = useState(defaultMeal ?? meals[0] ?? "Snacks");
  const [nutrients, setNutrients] = useState<Record<string, string>>(() =>
    Object.fromEntries(NUTRIENT_FIELDS.map(({ id }) => [id, labelValue(label?.nutrients[id])])));
  const [error, setError] = useState<string | null>(null);
  const [isPending, startTransition] = useTransition();
  const router = useRouter();
  const phone = usePhone();
  const titleId = useId();

  function updateNutrient(id: string, value: string) {
    setNutrients((prev) => ({ ...prev, [id]: value }));
  }

  function getNumericNutrients(): Record<string, number> {
    const result: Record<string, number> = {};
    for (const [id, val] of Object.entries(nutrients)) {
      if (!val.trim()) continue;
      const original = label?.nutrients[id];
      const num = original != null && val === labelValue(original) ? original : readNumber(val);
      if (Number.isFinite(num) && num >= 0) result[id] = num;
    }
    return result;
  }

  // Preview calculation: scale nutrients per 100g to the serving size
  const servingG = readNumber(servingWeight);
  const qty = readNumber(servingQty);
  const scale = (servingG * qty || 0) / 100;
  const previewKcal = (readNumber(nutrients["1008"]) || 0) * scale;
  const previewProtein = (readNumber(nutrients["1003"]) || 0) * scale;
  const previewFat = (readNumber(nutrients["1004"]) || 0) * scale;
  const previewCarbs = (readNumber(nutrients["1005"]) || 0) * scale;

  function handleSave() {
    if (localDiary && barcode.trim() && !gtin(barcode)) {
      setError("Check the barcode. Enter all 8, 12, 13 or 14 digits, including leading zeroes.");
      return;
    }
    const invalid = limitError("Food name", name) || limitError("Brand", brand)
      || limitError("Serving name", servingName);
    if (invalid) return setError(invalid);
    if (!name.trim()) {
      setError("Food name is required");
      return;
    }
    const unread = numberError(servingWeight) || numberError(servingQty)
      || NUTRIENT_FIELDS.map(nf => {
        const problem = numberError(nutrients[nf.id]);
        return problem && `${nf.label}: ${problem}`;
      }).find(Boolean);
    if (unread) return setError(unread);
    if (!validAmount(qty, servingG * qty)) {
      setError("Enter a positive serving weight and quantity, up to 100,000 g total.");
      return;
    }
    if (Object.values(nutrients).some(value => readNumber(value) < 0)) {
      setError("Nutrient values cannot be negative.");
      return;
    }
    const numericNutrients = getNumericNutrients();
    if (Object.keys(numericNutrients).length === 0) {
      setError("Enter at least one nutrient value");
      return;
    }
    setError(null);

    startTransition(async () => {
      const result = await createCustomFood({
        date,
        meal,
        description: name.trim(),
        ...(localDiary && barcode.trim() ? { gtin: gtin(barcode) } : {}),
        brand: brand.trim() || null,
        nutrients: numericNutrients,
        serving_name: servingName.trim() || (ml ? `${labelValue(servingG)} ml` : null),
        serving_weight_g: servingG,
        serving_qty: qty,
      });
      if ("error" in result && result.error) {
        setError(result.error);
        return;
      }
      router.refresh();
      onClose();
    });
  }

  return (
    <ModalOverlay
      onClose={onClose}
      labelledBy={titleId}
      className="w-[540px] max-w-full max-h-[90vh] overflow-y-auto"
    >
      {phone && <SheetTitle id={titleId} icon="snacks">{review ? "Review Food Label" : "Create Food"}</SheetTitle>}
      <div data-sheet-body="" className={sheet.form}>
      <div className={`mb-4 border-b border-border/40 pb-3 ${sheet.hint}`}>
        {!phone && <h2 id={titleId} className="text-lg font-bold">
          {review ? "Review food label" : "Create custom food"}
        </h2>}
        <p className="mt-0.5 text-xs text-text-dim">
          {ml ? (review ? "Check values per 100 ml against the package. " : "Nutrient values are per 100 ml. ") + "1 ml counts as 1\u00a0g. "
            : review ? "Check values per 100 g against the package. " : "Nutrient values are per 100 g. "}
          {review ? "Adding a serving saves a custom food." : "The serving below is what shows up in your diary on add."}
        </p>
        {label && <BarcodeCredit online={label.online} />}
      </div>

      {error && (
        <div
          role="alert"
          className="mb-3 text-xs text-red-400 bg-red-400/10 border border-red-400/20 rounded-md px-3 py-2"
        >
          {error}
        </div>
      )}

      {/* Food name + brand */}
      <div className="space-y-3 mb-4">
        <div>
          <label
            htmlFor="cf-name"
            className="block text-xs font-mono text-text-dim uppercase tracking-wider mb-1"
          >
            Food name *
          </label>
          <input
            id="cf-name"
            type="text"
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="e.g. Homemade granola"
            autoFocus={!(review && touchOnly())}
            className="w-full rounded-md border border-border bg-surface/40 px-3 py-2 text-sm text-foreground placeholder:text-text-dim focus:outline-none focus:border-accent focus:ring-2 focus:ring-accent/20 transition"
          />
        </div>
        <div>
          <label
            htmlFor="cf-brand"
            className="block text-xs font-mono text-text-dim uppercase tracking-wider mb-1"
          >
            Brand (optional)
          </label>
          <input
            id="cf-brand"
            type="text"
            value={brand}
            onChange={(e) => setBrand(e.target.value)}
            placeholder="e.g. Homemade"
            className="w-full rounded-md border border-border bg-surface/40 px-3 py-2 text-sm text-foreground placeholder:text-text-dim focus:outline-none focus:border-accent focus:ring-2 focus:ring-accent/20 transition"
          />
        </div>
      </div>

      {localDiary && <label className="block mb-4 text-xs text-text-dim">
        Barcode (optional)
        <input type="text" inputMode="numeric" maxLength={48} value={barcode}
          onChange={e => setBarcode(e.target.value)} placeholder="UPC, EAN or GTIN"
          className="mt-1 w-full rounded-md border border-border bg-surface/40 px-3 py-2 font-mono text-sm text-foreground placeholder:text-text-dim focus:border-accent" />
      </label>}
      {/* Serving definition */}
      <div className="mb-4">
        <span className="block text-xs font-mono text-text-dim uppercase tracking-wider mb-1">
          Serving
        </span>
        <div className="grid grid-cols-3 gap-3">
          <div>
            <label
              htmlFor="cf-srv-name"
              className="block text-[10px] text-text-dim mb-0.5"
            >
              Name
            </label>
            <input
              id="cf-srv-name"
              type="text"
              value={servingName}
              onChange={(e) => setServingName(e.target.value)}
              placeholder="slice, cup..."
              className="w-full rounded-md border border-border bg-surface/40 px-3 py-2 text-sm text-foreground placeholder:text-text-dim focus:outline-none focus:border-accent focus:ring-2 focus:ring-accent/20 transition"
            />
          </div>
          <div>
            <label
              htmlFor="cf-srv-weight"
              className="block text-[10px] text-text-dim mb-0.5"
            >
              {ml ? "Volume (ml)" : "Weight (g)"}
            </label>
            <NumberInput
              id="cf-srv-weight"
              step="any"
              min="0"
              value={servingWeight}
              onChange={(e) => setServingWeight(e.target.value)}
              className="w-full rounded-md border border-border bg-surface/40 px-3 py-2 text-sm text-foreground placeholder:text-text-dim focus:outline-none focus:border-accent focus:ring-2 focus:ring-accent/20 transition"
            />
          </div>
          <div>
            <label
              htmlFor="cf-srv-qty"
              className="block text-[10px] text-text-dim mb-0.5"
            >
              Quantity
            </label>
            <NumberInput
              id="cf-srv-qty"
              step="any"
              min="0"
              value={servingQty}
              onChange={(e) => setServingQty(e.target.value)}
              className="w-full rounded-md border border-border bg-surface/40 px-3 py-2 text-sm text-foreground placeholder:text-text-dim focus:outline-none focus:border-accent focus:ring-2 focus:ring-accent/20 transition"
            />
          </div>
        </div>
      </div>

      {/* Meal selector */}
      <div className="mb-4">
        <label className="block text-xs font-mono text-text-dim uppercase tracking-wider mb-1">
          Meal
        </label>
        <MealPicker meals={meals} meal={meal} onPick={setMeal} />
      </div>

      {/* Nutrient fields (per 100g) */}
      <div className="mb-4">
        <span className="block text-xs font-mono text-text-dim uppercase tracking-wider mb-2">
          Nutrients per {ml ? "100 ml" : "100g"}
        </span>
        <div className="grid grid-cols-1 min-[520px]:grid-cols-2 gap-x-4 gap-y-2">
          {NUTRIENT_FIELDS.map((nf) => (
            // min-w-0 on the cell + the input so the input's
            // intrinsic minimum width can shrink under the grid
            // column boundary — without this the inputs overflow
            // and stomp the next column's content.
            <div key={nf.id} className="flex items-center gap-2 min-w-0">
              <label
                htmlFor={`cf-n-${nf.id}`}
                className="text-xs text-text-dim w-16 shrink-0"
              >
                {nf.label}
              </label>
              <NumberInput
                id={`cf-n-${nf.id}`}
                step={review ? "any" : nf.step}
                min="0"
                value={nutrients[nf.id]}
                onChange={(e) => updateNutrient(nf.id, e.target.value)}
                placeholder="—"
                className="min-w-0 flex-1 rounded-md border border-border bg-surface/40 px-2 py-1.5 text-sm text-foreground placeholder:text-text-dim focus:outline-none focus:border-accent focus:ring-2 focus:ring-accent/20 transition"
              />
              <span className="text-[10px] text-text-dim w-8 shrink-0">
                {nf.unit}
              </span>
            </div>
          ))}
        </div>
      </div>

      {/* Serving preview */}
      <div className="flex gap-4 text-xs font-mono text-text-dim border-t border-border/50 pt-3 mb-4">
        <span className="text-[10px] uppercase tracking-wider">
          Total:
        </span>
        <span>
          <span className="text-accent font-semibold">
            {Math.round(previewKcal)}
          </span>{" "}
          kcal
        </span>
        <span>{Math.round(previewProtein * 10) / 10}P</span>
        <span>{Math.round(previewCarbs * 10) / 10}C</span>
        <span>{Math.round(previewFat * 10) / 10}F</span>
      </div>
      </div>

      {/* Actions */}
      <div data-sheet-foot="" className="flex gap-3">
        {!phone && <button
          type="button"
          onClick={onClose}
          className="flex-1 px-4 py-2 rounded-md border border-border text-sm text-text-dim transition-colors duration-150 hover:border-border/80 hover:bg-surface-light hover:text-foreground"
        >
          Cancel
        </button>}
        <button
          type="button"
          data-sheet-action="main"
          onClick={handleSave}
          disabled={isPending}
          className="flex-1 px-4 py-2 rounded-md bg-accent text-background text-sm font-semibold transition-all duration-150 hover:brightness-110 hover:shadow-lg hover:shadow-accent/20 disabled:opacity-40 disabled:hover:brightness-100 disabled:hover:shadow-none"
        >
          {isPending ? "Saving..." : "Save & add to diary"}
        </button>
      </div>
    </ModalOverlay>
  );
}
