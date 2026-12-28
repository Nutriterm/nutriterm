"use client";

import Link from "next/link";
import { NID, type NutrientRow, type NutrientSection } from "@/lib/nutrients";
import { NutrientPanel } from "../nutrients/NutrientPanel";
import { dispatchOpenNutrientTargetEditor } from "../nutrients/NutrientTargetEditor";
import { usePhone } from "../usePhone";
import { DiaryIcon } from "./DiaryIcon";

export function NutrientSidebar({
  summary,
  waterMl,
  waterTargetMl,
  date,
  entryCount,
}: {
  summary: NutrientRow[];
  waterMl: number;
  waterTargetMl: number;
  date?: string;
  entryCount?: number;
}) {
  const phone = usePhone();
  const bySection = (section: NutrientSection) =>
    summary.filter((row) => row.info.section === section && row.info.id !== NID.WATER);

  // The sidebar uses the water log, not the nutrient from food on /nutrients.
  const water: NutrientRow = {
    info: {
      id: NID.WATER,
      name: "Water",
      unit: "ml",
      rda: waterTargetMl,
      ul: null,
      section: "other",
      group: null,
    },
    consumed: waterMl,
    pct: waterTargetMl > 0 ? (waterMl / waterTargetMl) * 100 : null,
    overUl: false,
    breakdown: [],
  };

  return (
    <div>
      <div className="mb-4 flex flex-wrap items-center gap-x-2.5 gap-y-1" data-section-bar="">
        <h2 className="text-[13px] font-medium uppercase tracking-wider">Nutrients</h2>
        {entryCount !== undefined && (
          <span className="text-xs text-text-faint">
            {entryCount === 0 ? "Nothing logged" : `${entryCount} ${entryCount === 1 ? "entry" : "entries"}`}
          </span>
        )}
        {phone ? <Link href={"/app/nutrients" + (date ? "?date=" + date : "")}>
          View All <DiaryIcon name="right" size={14} />
        </Link> : <button
          type="button"
          aria-haspopup="dialog"
          className="ml-auto inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-border px-2 py-1 text-xs text-text-dim hover:border-accent hover:text-accent focus-visible:outline-accent"
          onClick={() => dispatchOpenNutrientTargetEditor()}
        >
          <svg aria-hidden="true" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
            <path d="M3 7h3m6 0h9M3 17h9m6 0h3" />
            <circle cx="9" cy="7" r="3" />
            <circle cx="15" cy="17" r="3" />
          </svg>
          Targets
        </button>}
      </div>
      <NutrientPanel
        key={date}
        compact
        groups={[
          { title: "Summary", rows: [...bySection("summary"), water] },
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
    </div>
  );
}
