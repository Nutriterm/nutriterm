import { LIMITS, readNumber, within } from "@/lib/numbers";

/** Accept catalog portions and the compact form reconstructed from a log. */
export type Portion = {
  unit?: string;
  g?: number;
  desc?: string;
  gram_weight?: number;
  description?: string;
};

// Both clients route catalog reads to the diary they have open.
const CATALOG = "/api/catalog";

export function portionGrams(p: Portion): number {
  return p.gram_weight ?? p.g ?? 0;
}

/**
 * The weight to save for a portion. Under a gram is a real portion: the
 * catalog's supplements have scoops and capsules of 0.1 g, and rounding
 * those up to 1 g over-counted their nutrients. Only a portion with no
 * weight, an empty or zero quantity, falls back to 1 g.
 */
export function gramsToSave(grams: number): number {
  return grams > 0 ? grams : 1;
}

/** A weight to read: whole grams, or under one gram enough of it not to say 0. */
export function formatGrams(grams: number): string {
  if (grams <= 0 || grams >= 1) return grams.toFixed(0);
  return Number(grams.toPrecision(2)).toString();
}

/** A weight for a quantity box: whole grams, keeping what a sub-gram portion needs. */
export function gramsInputValue(grams: number): string {
  if (grams >= 1) return Math.round(grams).toString();
  return Number(grams.toFixed(3)).toString();
}

export function servingCount(n: number): string {
  return n === 1 ? "1 serving" : `${Number(n.toPrecision(5))} servings`;
}

export function portionLabel(p: Portion): string {
  return p.description ?? p.desc ?? p.unit ?? "serving";
}

/** Edit what was logged, including a custom unit the catalog doesn't list. */
export function loggedAmount(grams: number, qty: number, unit?: string | null) {
  const label = unit?.trim();
  if (!label || /^(?:g|grams?)$/i.test(label) || !(qty > 0) || !(grams > 0)) {
    return { qty: grams, portion: null };
  }
  // The terminal stores a raw weight as a count of 100 g units and
  // labels it with the rounded TOTAL. A real "30g" portion has a count
  // of its own, so check both the scale and the label before converting.
  const weight = /^(\d+(?:\.\d+)?)\s*g$/i.exec(label);
  if (weight && Math.abs(qty * 100 - grams) <= grams * 1e-9 &&
      Math.abs(Number(weight[1]) - grams) <= 0.5) {
    return { qty: grams, portion: null };
  }
  return { qty, portion: { desc: label, g: grams / qty } };
}

/** A number, or a kitchen fraction such as 1/2 or 1 1/2. */
export function parseAmount(value: string): number {
  const fraction = /^(?:(\d+)\s+)?(\d+)\/(\d+)$/.exec(value.trim());
  return fraction
    ? Number(fraction[1] ?? 0) + Number(fraction[2]) / Number(fraction[3])
    : readNumber(value);
}

export function validAmount(qty: number, grams: number) {
  return Number.isFinite(qty) && qty > 0 && within(grams, LIMITS.grams);
}

export async function fetchPortions(foodId: number): Promise<Portion[]> {
  try {
    const res = await fetch(`${CATALOG}/food/${foodId}`);
    if (!res.ok) return [];
    const data = await res.json();
    return (data.portions ?? []) as Portion[];
  } catch {
    return [];
  }
}
