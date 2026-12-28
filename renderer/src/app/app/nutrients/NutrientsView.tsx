"use client";

import type { ComponentProps } from "react";
import type { NutrientRow, NutrientSection } from "@/lib/nutrients";
import { NutrientTargetEditor } from "./NutrientTargetEditor";
import { NutrientPanel } from "./NutrientPanel";
import { CalorieTargetPrompt } from "../CalorieTargetPrompt";
import { CalendarPicker } from "../CalendarPicker";
import { usePhone } from "../usePhone";

export type NutrientsViewProps = {
  date: string;
  entryCount: number;
  foodCount: number;
  summary: NutrientRow[];
  targetEditorRows: ComponentProps<typeof NutrientTargetEditor>["nutrients"];
};

export function NutrientsView({
  date, entryCount, foodCount, summary, targetEditorRows,
}: NutrientsViewProps) {
  const bySection = (s: NutrientSection) =>
    summary.filter((r) => r.info.section === s);
  const phone = usePhone();
  const logged = (
    <p className="text-text-dim text-xs">
      {entryCount === 0
        ? "No entries logged"
        : `${entryCount} ${entryCount === 1 ? "entry" : "entries"} · ${foodCount} ${foodCount === 1 ? "food" : "foods"} matched`}
    </p>
  );

  return (
    <div>
      {/* Header */}
      <div className="flex flex-wrap gap-3 items-center justify-between mb-5" data-page-heading="">
        <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
          <h1 className="text-2xl font-bold">Nutrients</h1>
          {!phone && logged}
        </div>
        <div className="flex flex-wrap items-center justify-end gap-3 ml-auto">
          <CalendarPicker date={date} basePath="/app/nutrients" />
          <NutrientTargetEditor nutrients={targetEditorRows} hideTrigger={phone} />
        </div>
      </div>

      <NutrientPanel
        key={date}
        groups={[
          { title: "Summary", rows: bySection("summary") },
          { title: "Fats", rows: bySection("fats") },
          { title: "Carbs", rows: bySection("carbs") },
          { title: "Essential Amino Acids", rows: bySection("essential_aa") },
          { title: "Other Amino Acids", rows: bySection("other_aa") },
          { title: "Vitamins", rows: bySection("vitamins"), right: true },
          { title: "Carotenoids", rows: bySection("carotenoids"), right: true },
          { title: "Minerals", rows: bySection("minerals"), right: true },
          { title: "Other", rows: bySection("other"), right: true },
        ]}
      />
      {phone && <div className="mt-3 px-0.5">{logged}</div>}
      {/* Headless modal — listens for clicks on the Energy row
          (NutrientPanel routes Energy clicks here) and offers a
          jump to /app/profile where calorie inputs live. */}
      <CalorieTargetPrompt />
    </div>
  );
}
