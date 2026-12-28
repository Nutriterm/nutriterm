import { useId } from "react";
import type { DiaryDaySnapshot } from "@/lib/diary-summary";
import { NID } from "@/lib/nutrients";
import { CalorieClickArea } from "../CalorieTargetPrompt";
import { dispatchOpenNutrientTargetEditor } from "../nutrients/NutrientTargetEditor";
import { WaterControls, QuickSleepLog, QuickWeightLog, QuickBodyFatLog, DailyNote } from "./DiaryActions";
import { DiaryIcon } from "./DiaryIcon";
import { usePhone } from "../usePhone";
import styles from "./DayOverview.module.css";

const macros = [
  { key: "protein", id: NID.PROTEIN, label: "Protein" },
  { key: "carbs", id: NID.CARBS, label: "Carbs" },
  { key: "fat", id: NID.FAT, label: "Fat" },
] as const;
const whole = new Intl.NumberFormat("en-US", { maximumFractionDigits: 0 });
const grams = new Intl.NumberFormat("en-US", { maximumFractionDigits: 2 });

function EnergyDial({ percent }: { percent: number }) {
  const gradient = useId();
  const fill = Math.max(0, Math.min(percent, 100));
  const text = whole.format(percent) + "%";
  return (
    <svg className={styles.dial} viewBox="0 0 108 108" aria-hidden="true" fill="none">
      <defs>
        <linearGradient id={gradient} x1="0" y1="0" x2="1" y2="1">
          <stop stopColor="currentColor" />
          <stop offset="1" stopColor="var(--ring-end)" />
        </linearGradient>
      </defs>
      <circle cx="54" cy="54" r="47" stroke="var(--track)" strokeWidth="6" />
      {fill > 0 && (
        <g transform="rotate(-90 54 54)">
          <circle cx="54" cy="54" r="47" stroke={`url(#${gradient})`} pathLength="100"
            strokeDasharray={`${fill} 101`} strokeLinecap="round" strokeWidth="6" />
          <circle cx="101" cy="54" r="2.9" fill="var(--foreground)" transform={`rotate(${fill * 3.6} 54 54)`} />
        </g>
      )}
      {Array.from({ length: 50 }, (_, i) =>
        <path key={i} d={i % 5 ? "M54 14v3" : "M54 14v6"} transform={`rotate(${i * 7.2} 54 54)`}
          stroke="currentColor" opacity={i * 2 < fill ? .55 : .16} strokeWidth="1.4" />
      )}
      <text x="54" y="61" textAnchor="middle" fill="currentColor" fontSize={Math.min(20, 92 / text.length)}>
        {text}
      </text>
    </svg>
  );
}

export function DayOverview({ day }: { day: DiaryDaySnapshot }) {
  const phone = usePhone();
  const { date, budget, dayTotal, nutrientSummary } = day;
  const energy = nutrientSummary.find(row => row.info.id === NID.ENERGY);
  const missing = energy?.coverage;
  const goal = budget != null && budget > 0 ? budget : null;
  const left = goal != null && !missing ? Math.round(goal) - Math.round(dayTotal.kcal) : null;
  const percent = goal != null && !missing ? dayTotal.kcal / goal * 100 : null;
  const total = missing && missing.missing === missing.total ? "—" : whole.format(dayTotal.kcal);
  const hint = missing ? "Some foods lack energy data"
    : left == null ? "Set a daily budget"
    : `${whole.format(Math.abs(left))} kcal ${left < 0 ? "over" : "left"}`;

  return (
    <div className={styles.overview}>
      <div className={styles.hero}>
        <CalorieClickArea
          ariaLabel={`Daily energy, ${total}${goal ? " of " + whole.format(goal) : ""} kcal, ${hint}. Open calorie-target settings`}
          className={`${styles.energy} ${left != null && left < 0 ? styles.over : ""}`}
        >
          <span className={styles.summary}>
            <span className={styles.eyebrow}><DiaryIcon name="flame" size={18} /> Daily energy <DiaryIcon name="right" size={13} /></span>
            <span className={styles.total}>
              <strong>{total}</strong>
              <small>{goal ? "/ " + whole.format(goal) + " " : ""}kcal</small>
            </span>
            <span className={left == null ? styles.hint : styles.remaining}>{hint}</span>
            {goal == null && day.activityKcal > 0 && (
              <small>Activity · {whole.format(day.activityKcal)} kcal</small>
            )}
          </span>
          {percent == null
            ? <span className={styles.noDial}><DiaryIcon name="target" size={44} /></span>
            : <EnergyDial percent={percent} />}
        </CalorieClickArea>
        <div className={styles.macros}>
          {macros.map(({ key, id, label }) => {
            // The macro shortcut edits the exact target shown under Nutrients.
            const row = nutrientSummary.find(item => item.info.id === id);
            const target = row?.info.rda;
            const coverage = row?.coverage;
            const unknown = coverage && coverage.missing === coverage.total;
            const amount = unknown ? "—" : whole.format(dayTotal[key]) + (coverage ? "+" : "");
            return (
              <button key={id} type="button" aria-haspopup="dialog" className={styles[key]}
                title={`${coverage ? "Incomplete data. " : ""}Edit ${label.toLowerCase()} target`}
                onClick={() => dispatchOpenNutrientTargetEditor({ nutrientId: id })}>
                <span>{label}</span>
                <span className={styles.amount}>
                  <b>{amount}</b>
                  <small>{target == null ? "g" : ` / ${grams.format(target)}${phone ? " g" : "g"}`}</small>
                </span>
                <span className={styles.track} aria-hidden="true">
                  {row?.pct != null && <span data-over={row.overUl} style={{ width: Math.min(100, row.pct) + "%" }} />}
                </span>
              </button>
            );
          })}
        </div>
        <WaterControls date={date} currentMl={day.waterMl} targetMl={day.waterTargetMl} />
      </div>
      <div className={styles.journal} data-journal="">
        {phone && <div data-section-bar=""><h2>Journal</h2></div>}
        <div className={styles.card}>
          <div className={styles.stats}>
            <div><span><DiaryIcon name="dinner" />Sleep</span>
              <QuickSleepLog date={date} currentHours={day.sleepHours} />
            </div>
            <div><span><DiaryIcon name="weight" />Weight</span>
              <QuickWeightLog date={date} currentWeight={day.weightOnDate} readingDate={day.weightDate} />
            </div>
            <div><span><DiaryIcon name="fat" />Body fat</span>
              <QuickBodyFatLog date={date} currentBodyFat={day.bodyFatOnDate} readingDate={day.bodyFatDate} />
            </div>
          </div>
          {phone && (
            <a href="#day-activities" className={styles.activity}>
              <DiaryIcon name="pulse" size={18} />Activity
              <span>{day.activityKcal > 0 ? "+" : ""}{whole.format(day.activityKcal)} kcal</span>
              <DiaryIcon name="right" size={13} />
            </a>
          )}
          <div className={styles.note}>
            <DiaryIcon name="note" />
            <DailyNote date={date} currentNote={day.note} />
          </div>
        </div>
      </div>
    </div>
  );
}
