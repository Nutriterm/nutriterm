"use client";

import Link from "next/link";
import type { ComponentProps } from "react";
import { NUTRIENTS } from "@/lib/nutrients";
import { bmiCategoryColorClass, type macroGramsForBudget } from "@/lib/nutrition";
import { DiaryIcon } from "../diary/DiaryIcon";
import { Icon, sectionIcons } from "../nutrients/SectionIcon";
import { usePhone } from "../usePhone";
import ProfileForm from "./ProfileForm";
import { ProfileIcon } from "./ProfileIcon";
import type { TrendSample } from "./ProfileTrendChart";
import { ProfileTrendsSection } from "./ProfileTrendsSection";
import styles from "./Profile.module.css";
import sheets from "./ProfileSheets.module.css";

export type ProfileViewProps = Omit<ComponentProps<typeof ProfileForm>, "children"> & {
  latestBodyFat: { body_fat_pct: number; date: string } | null;
  bmiValue: number | null;
  bmiLabel: string | null;
  bmrValue: number | null;
  tdeeValue: number | null;
  budget: number | null;
  macroGrams: ReturnType<typeof macroGramsForBudget>;
  weightSeries: TrendSample[];
  sleepSeries: TrendSample[];
  bodyFatSeries: TrendSample[];
};

export function ProfileView({
  initial, latestWeight, latestBodyFat, macroTargets,
  bmiValue, bmiLabel, bmrValue, tdeeValue, budget, macroGrams,
  weightSeries, sleepSeries, bodyFatSeries,
}: ProfileViewProps) {
  // These are the saved profile estimates. Diary entries and exercise
  // credits are not part of this page's data or this base budget.
  const restingShare = bmrValue != null && bmrValue > 0 && tdeeValue != null && tdeeValue >= bmrValue
    ? Math.round(100 * bmrValue / tdeeValue)
    : null;
  // The same grams the diary counts towards in each mode.
  const mode = initial.nutrition_mode;
  const [protein, carbs, fat] = mode === "macros"
    ? [macroGrams?.protein, macroGrams?.carbs, macroGrams?.fat]
    : macroTargets.map(target => mode === "targets" ? target.currentRda : target.defaultRda);
  const macros = ([["Protein", protein, 4], ["Carbs", carbs, 4], ["Fat", fat, 9]] as const)
    .map(([name, grams, energy]) => ({ name, grams: budget == null ? null : grams ?? null, kcal: (grams ?? 0) * energy }));
  const macroKcal = macros.reduce((sum, macro) => sum + macro.kcal, 0);
  const amount = (grams: number | null) => grams == null ? "—" : Math.round(grams * 10) / 10 + " g";
  const phone = usePhone();
  const kcal = (value: number | null) => value == null ? "—" : whole(value) + (phone ? "" : " kcal");
  return (
    <ProfileForm initial={initial} latestWeight={latestWeight} macroTargets={macroTargets}>{(edit, parts) =>
      <div className={styles.overview} data-profile-overview="">
        <section className={`${styles.card} ${styles.energy}`} data-profile-energy="">
          <h2 className={styles.title}>{phone ? (
            <button type="button" aria-haspopup="dialog" onClick={() => edit("activity")}>
              <ProfileIcon name="energy" size={17} />Base Budget<DiaryIcon name="right" size={14} />
            </button>
          ) : <><ProfileIcon name="energy" />Base Budget</>}</h2>
          <div className={styles.budget}>
            <strong>{budget == null ? "—" : whole(budget)}</strong>{phone ? " kcal / day" : " kcal"}
            <p className={styles.caption}>
              {budget == null ? "Complete your profile and log a weight to see a budget."
                : phone ? "Before logged activity" : "Before activities logged in your diary"}
            </p>
          </div>
          {!phone && <dl className={styles.macros}>
            {macros.map(({ name, grams }) => <div key={name}><dt>{name}</dt><dd>{amount(grams)}</dd></div>)}
          </dl>}
          <dl className={styles.stats}>
            <div>
              <dt title="Resting energy">BMR</dt>
              <dd>{kcal(bmrValue)}{restingShare != null && <small>{restingShare}% of TDEE</small>}</dd>
            </div>
            <div><dt title="Daily burn">TDEE</dt><dd>{kcal(tdeeValue)}</dd></div>
            <div>
              <dt>BMI</dt>
              <dd>{bmiValue != null && bmiLabel ? (
                <>{bmiValue.toFixed(1)}<small className={bmiCategoryColorClass(bmiLabel)}>{bmiLabel}</small></>
              ) : "—"}</dd>
            </div>
          </dl>
        </section>
        {parts}
        <ProfileTrendsSection
          weight={weightSeries}
          sleep={sleepSeries}
          bodyFat={bodyFatSeries}
          latestWeight={latestWeight && { date: latestWeight.date, value: latestWeight.weight }}
          latestBodyFat={latestBodyFat && { date: latestBodyFat.date, value: latestBodyFat.body_fat_pct }}
        >
          {phone && <section data-profile-targets="">
            <div data-section-bar="">
              <h2>Daily Targets</h2>
              <button type="button" aria-haspopup="dialog" onClick={() => edit("nutrition")}>Edit Mode</button>
            </div>
            <div className={`${styles.card} ${sheets.targets}`}>
              {budget != null && macroKcal > 0 && <div className={styles.bar} aria-hidden="true">
                {macros.map(({ name, kcal }) => <i key={name} style={{ flexGrow: kcal }} />)}
              </div>}
              <dl>
                {macros.map(({ name, grams, kcal }) => (
                  <div key={name}>
                    <dt>{name}</dt>
                    <dd>{amount(grams)}{grams != null && macroKcal > 0 && <small> ({Math.round(kcal / macroKcal * 100)}%)</small>}</dd>
                  </div>
                ))}
              </dl>
              <Link href="/app/nutrients" className={sheets.link}>
                <Icon path={sectionIcons.vitamins} />All Nutrients
                <span>{NUTRIENTS.length} entries</span><DiaryIcon name="right" size={14} />
              </Link>
            </div>
          </section>}
        </ProfileTrendsSection>
      </div>}
    </ProfileForm>
  );
}

function whole(value: number) {
  return Math.round(value).toLocaleString("en-US");
}
