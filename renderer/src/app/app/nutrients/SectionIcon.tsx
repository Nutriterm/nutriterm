import type { NutrientSection } from "@/lib/nutrients";

export const sectionIcons: Record<NutrientSection, string> = {
  summary: "M2 13h5l3-9 4 16 3-10 1 3h4",
  fats: "M12 2c-2 4-7 8-7 13a7 7 0 1 0 14 0c0-5-5-9-7-13ZM9 15a3 3 0 0 0 3 3",
  carbs: "M4 21 17 8M8 17q-6 0-5-7 6 1 5 7Zm0 0q1-6 7-5 0 6-7 5Zm5-5q-6 0-5-7 6 1 5 7Zm0 0q1-6 7-5 0 6-7 5Zm3-3q-1-6 5-7 1 6-5 7Z",
  essential_aa: "M6 3c0 11 12 7 12 18M18 3c0 11-12 7-12 18M7 6h10M9 9h6M9 15h6M7 18h10",
  other_aa: "M15 6a3 3 0 1 1-6 0 3 3 0 0 1 6 0ZM9 17a3 3 0 1 1-6 0 3 3 0 0 1 6 0Zm12 0a3 3 0 1 1-6 0 3 3 0 0 1 6 0ZM8 14l2.5-5m3 0 2.5 5M9 17h6",
  vitamins: "M5 18C-1 5 15 8 20 2c2 15-6 21-15 16Zm-2 3 12-11",
  carotenoids: "M17 12a5 5 0 1 1-10 0 5 5 0 1 1 10 0ZM12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5",
  minerals: "m12 2 9 5v10l-9 5-9-5V7zM3 7l9 5 9-5M12 12v10",
  other: "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z",
};

export function Icon({ path }: { path: string }) {
  return (
    <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none"
      stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
      <path d={path} />
    </svg>
  );
}
