import Link from "next/link";
import type { DiaryDaySnapshot } from "@/lib/db/diary-day-snapshot";
import styles from "./EnergyTile.module.css";

type EnergyDay = Pick<DiaryDaySnapshot,
  "energy" | "budget" | "dayTotal" | "activities" | "activityKcal" | "weightOnDate"
>;

const kcal = new Intl.NumberFormat("en-US", { maximumFractionDigits: 0 });

function Line({ label, note, value, step, total }: {
  label: string;
  note?: string;
  value: number;
  step?: boolean;
  total?: boolean;
}) {
  return (
    <tr className={total ? styles.total : undefined}>
      <th scope="row">
        {label}
        {note && <small>{note}</small>}
      </th>
      <td className={styles.sign}>{step && (value < 0 ? "−" : "+")}</td>
      <td className={styles.value}>{kcal.format(step ? Math.abs(value) : value)}</td>
    </tr>
  );
}

function Figure({ label, value }: { label: string; value: number }) {
  return <div><span>{label}</span><strong>{kcal.format(value)}</strong></div>;
}

export function EnergyTile({ day }: { day: EnergyDay }) {
  const { energy, budget, weightOnDate, activityKcal } = day;
  const heading = (
    <div className={styles.heading} data-section-bar="">
      <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor"
        strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round">
        <path d="M12 2c2 6-5 7-4 12-2-1-2-4-2-4C1 18 8 22 12 22s8-3 8-8c0-4-3-8-8-12Z" />
        <path d="M10 21c-2-3 2-5 2-7 3 3 4 5 2 7" />
      </svg>
      <h2>Calorie estimate</h2>
      {budget != null && <span>kcal</span>}
    </div>
  );
  if (budget == null) {
    return (
      <>
        {heading}
        <p className={styles.hint}>
          For an estimate, add your sex, age and height in <Link href="/app/profile">Profile</Link>{" "}
          and log a weight on or before this day.
        </p>
      </>
    );
  }

  const counted = day.activities.filter((a) => a.included).length;
  // The equation should balance at the same precision as its two operands.
  const left = Math.round(budget) - Math.round(day.dayTotal.kcal);
  const targets = energy?.macroTargets;
  const custom = energy?.level === "custom";
  const allowance = <Figure label="Budget" value={budget} />;
  const eaten = <Figure label="Eaten" value={day.dayTotal.kcal} />;
  return (
    <div className={styles.estimate}>
      {heading}
      <div className={styles.balance} role="group" aria-label="Daily balance in kcal" data-over={left < 0}>
        {left < 0 ? eaten : allowance}
        <span aria-hidden="true">−</span>
        {left < 0 ? allowance : eaten}
        <span aria-hidden="true">=</span>
        <Figure label={left < 0 ? "Over" : "Left"} value={Math.abs(left)} />
      </div>
      {energy && (
        <details className={styles.details}>
          <summary>
            <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" stroke="currentColor"
              strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
              <path d="m6 3 5 5-5 5" />
            </svg>
            Estimate breakdown
            <span>{kcal.format(budget)} kcal</span>
          </summary>
          <table className={styles.energy} aria-label="Calorie estimate in kcal">
            <tbody>
              <Line label="BMR" value={energy.bmr}
                note={weightOnDate == null ? "Mifflin–St Jeor" : `Mifflin–St Jeor at ${weightOnDate} kg`} />
              <Line label="Activity level" note={energy.level} value={energy.base - energy.bmr} step />
              {energy.extra !== 0 && (
                <Line label="Extra activity" note="Daily, from Profile" value={energy.extra} step />
              )}
              <Line label={custom ? "Custom base" : "TDEE"} note="Before logged activities"
                value={energy.base + energy.extra} total />
              <Line label="Activities" note={counted ? `${counted} counted` : "None counted"}
                value={activityKcal} step />
              {!!energy.tefKcal && <Line label="Digestion" note="Thermic effect of food" value={energy.tefKcal} step />}
              <Line label={custom ? "Adjusted base" : "Burned"} note={custom ? undefined : "Estimated"}
                value={energy.base + energy.extra + activityKcal + (energy.tefKcal ?? 0)} total />
              {energy.goal !== 0 && (
                <>
                  <Line label="Goal" note={energy.goal < 0 ? "Deficit" : "Surplus"} value={energy.goal} step />
                  <Line label="Budget" value={budget} total />
                </>
              )}
            </tbody>
          </table>
          {targets && (
            <p className={styles.hint}>
              Macro targets · P {targets.protein} g · C {targets.carbs} g · F {targets.fat} g
            </p>
          )}
        </details>
      )}
    </div>
  );
}
