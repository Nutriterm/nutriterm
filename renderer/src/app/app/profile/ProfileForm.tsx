"use client";

import Link from "next/link";
import { Fragment, useEffect, useRef, useState } from "react";
import { useRouter } from "next/navigation";
import type { ProfileData } from "./actions";
import { firstError, profileErrors, useProfileEdits } from "./useProfileEdits";
import { localDiary } from "../installed/mode";
import { ACTIVITY_LEVELS, weightGoalLabel } from "@/lib/nutrition";
import { formatShortDate } from "@/lib/format";
import { LIMITS } from "@/lib/numbers";
import { leave } from "@/lib/unsaved";
import { DiaryIcon } from "../diary/DiaryIcon";
import { DialogButton, DialogFrame } from "../DialogFrame";
import { usePhone } from "../usePhone";
import {
  Card, ImperialHeight, MacroInput, MacroTargetRow, orBlank, Row, Segment, UnitField, type MacroTarget,
} from "./ProfileFields";
import { ProfileIcon } from "./ProfileIcon";
import { PartList, ProfileSheet, type Part, type PartInfo } from "./ProfileSheets";
import styles from "./Profile.module.css";
import sheets from "./ProfileSheets.module.css";

export type { MacroTarget };

/** Weight + the date it was logged. It is only changed in the diary. */
export type LatestWeight = { weight: number; date: string };

type Props = {
  /** The rest of the page. A phone has the form's parts among it, and opens
   *  one with `edit`. */
  children?: (edit: (part: Part) => void, parts: React.ReactNode) => React.ReactNode;
  initial: ProfileData;
  latestWeight: LatestWeight | null;
  macroTargets: MacroTarget[];
};

type NutritionMode = "recommended" | "targets" | "macros";
type HeightUnit = "cm" | "ftin";

const NUTRITION_MODES = [
  ["recommended", "Recommended"],
  ["targets", "Targets"],
  ["macros", "Macros"],
] as const;

// Keep the same nine quick-select rates as the TUI.
const WEIGHT_GOAL_PRESETS = [-0.75, -0.5, -0.25, -0.1, 0, 0.1, 0.25, 0.5, 0.75]
  .map(rate => [rate, signed(rate)] as const);

export default function ProfileForm({
  children,
  initial,
  latestWeight,
  macroTargets,
}: Props) {
  const [step, setStep] = useState<number | null>(null);
  const guided = step !== null;
  const phone = usePhone();
  const [opened, setOpened] = useState<Part | "all" | null>(null);
  const sheet = phone && !guided ? opened : null;
  const progress = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (step !== null) progress.current?.focus();
  }, [step]);
  const router = useRouter();
  const root = useRef<HTMLDivElement>(null);
  const lastField = useRef<HTMLInputElement>(null);
  const { form, dirty, pending, edit: set, flush, discard, feedback, setFeedback } =
    useProfileEdits(initial, () => router.refresh(),
      () => root.current?.querySelector<HTMLInputElement>("input:invalid") ?? lastField.current);
  const [heightUnit, setHeightUnit] = useState<HeightUnit>("cm");
  const mode = form.nutrition_mode as NutritionMode;
  const isMacros = mode === "macros";
  const isCustomActivity = form.activity_level === "custom";
  const macroSum = form.protein_pct + form.carbs_pct + form.fat_pct;
  const rate = form.weight_goal_kg_per_week;
  const errors = profileErrors(form);
  /** The message above, repeated next to its field. */
  const said = (error: string | false) =>
    feedback?.type === "error" && feedback.message === error ? error : undefined;

  function goTo(next: number | null) {
    if (!dirty) setFeedback(null);
    setStep(next);
  }

  function nextStep(step: number) {
    const { age, height, extra, target, split, rate } = errors;
    const error = firstError([{ age, height }, { extra, target }, { split }, { rate }][step] ?? {});
    if (error) return setFeedback({ type: "error", message: error });
    if (steps[step + 1]) return goTo(step + 1);
    void flush(true).then(ok => { if (ok) goTo(null); });
  }

  const { age, height, extra, target } = errors;
  const shown = guided ? step : ["personal", "activity", "nutrition", "goal"].indexOf(sheet ?? "");

  /** The sheet stays when something in it can't be saved. What another one
   *  lacks is said on the page. */
  const close = () => leave(() => {
    if (!dirty) setFeedback(null);
    setOpened(null);
  }, () => {
    if (![age || height, extra || target, errors.split, errors.rate][shown]) setOpened(null);
  });

  // A step shows what is wrong next to its field, so only a screen reader
  // needs to hear it here too.
  const beside =
    [age || height, extra || target, "", errors.rate, ""].some((error, i) => i === shown && said(error));
  const status = pending ? <span role="status" className={styles.caption}>Saving…</span>
    : feedback?.type === "success" ? (
      <span role="status" className={styles.success}>
        {feedback.message}
        {!guided && localDiary && !latestWeight && form.calorie_target == null &&
          <> <Link href="/app/diary" className="underline">Log your weight in Diary for a calorie estimate →</Link></>}
      </span>
    ) : feedback && (
      <div role="alert" className={styles.error}>
        {dirty && "Not saved. "}<span className={beside ? "sr-only" : undefined}>{feedback.message}</span>{" "}
        {feedback.type === "failed" &&
          <button type="button" className="underline" onClick={() => void flush()}>Retry</button>}{" "}
        {dirty && <button type="button" className="underline" onClick={discard}>Discard changes</button>}
      </div>
    );

  const personal = (
    <Card title="My Profile" icon="personal">
      <Row label="Age" htmlFor="profile-age" error={said(errors.age)}>
        <UnitField unit="years" id="profile-age" value={orBlank(form.age)}
          onValue={age => set("age", age ?? 0)} min={1} max={150} />
      </Row>
      <Row label="Sex" htmlFor="profile-sex">
        <select id="profile-sex" value={form.sex} onChange={e => set("sex", e.target.value)}>
          <option value="male">Male</option>
          <option value="female">Female</option>
        </select>
      </Row>
      <Row label="Height" error={said(errors.height)}>
        {heightUnit === "cm"
          ? <UnitField unit="" aria-label="Centimetres" value={orBlank(form.height_cm)}
              onValue={cm => set("height_cm", cm ?? 0)} min={LIMITS.heightCm[0]} max={LIMITS.heightCm[1]} step={0.1} />
          : <ImperialHeight cm={form.height_cm} onChange={cm => set("height_cm", cm)} />}
        <Segment value={heightUnit} options={[["cm", "cm"], ["ftin", "ft / in"]]} onChange={setHeightUnit} />
      </Row>
      <Row label="Current weight">
        {latestWeight && <strong>{latestWeight.weight.toFixed(1)} kg</strong>}
        <Link href="/app/diary" className={styles.link} title={latestWeight ? "Edit in Diary" : undefined}>
          <ProfileIcon name="diary" size={15} />
          {latestWeight ? formatShortDate(latestWeight.date) : "Log in Diary"}
        </Link>
      </Row>
    </Card>
  );
  const activity = (
    <Card title="Activity" icon="activity">
      <Row label="Activity level" htmlFor="profile-activity"
        note={isCustomActivity ? "Set calorie target or extra activity below."
          : ACTIVITY_LEVELS.find(level => level.key === form.activity_level)?.description}>
        <select id="profile-activity" value={form.activity_level}
          onChange={e => set("activity_level", e.target.value)}>
          {ACTIVITY_LEVELS.map(level => (
            <option key={level.key} value={level.key}>{level.label} ({level.multiplier}×)</option>
          ))}
          <option value="custom">Custom</option>
        </select>
      </Row>
      <Row label="Additional activity" htmlFor="profile-extra-kcal" error={said(errors.extra)}>
        <UnitField unit="kcal" id="profile-extra-kcal" aria-label="Additional activity kcal"
          value={form.additional_activity_kcal}
          onValue={kcal => set("additional_activity_kcal", kcal ?? NaN)}
          min={LIMITS.extraActivity[0]} max={LIMITS.extraActivity[1]} step={10} />
      </Row>
      <Row label="Calorie target" htmlFor="profile-calorie-target" error={said(errors.target)}
        note={isCustomActivity ? "Before logged activities. Blank or 0 is automatic."
          : "Select Custom to set a target."}>
        <UnitField unit="kcal" id="profile-calorie-target"
          value={isCustomActivity ? form.calorie_target : null}
          onValue={kcal => set("calorie_target", orBlank(kcal))}
          min={0} max={1000000} step={1} disabled={!isCustomActivity} placeholder="Auto" />
      </Row>
      <Row label="Thermic effect of food" note="Count toward daily budget">
        <Segment value={form.tef_enabled ? "on" : "off"} options={[["off", "Off"], ["on", "On"]]}
          onChange={key => set("tef_enabled", key === "on")} />
      </Row>
    </Card>
  );
  const nutrition = (
    <Card title="Nutrition Mode" icon="nutrition">
      <Segment className={styles.mode} value={mode} options={NUTRITION_MODES}
        onChange={mode => set("nutrition_mode", mode)} />
      {mode === "recommended" && <p className={styles.caption}>
        Use the recommended protein, carbs and fat. Other custom targets still apply.
      </p>}
      {mode === "targets" && guided && <p className={styles.caption}>
        You can edit individual targets on the Nutrients tab.
      </p>}
      {mode === "targets" && !guided && <>
        <div className={styles.targets}>
          <div className={styles.targetRow} aria-hidden="true">
            <span>Nutrient</span><span>Target</span><span>Upper limit</span>
          </div>
          {macroTargets.map(target => <MacroTargetRow key={target.id} target={target} />)}
        </div>
        <Link href="/app/nutrients" className={styles.link}>
          <ProfileIcon name="diary" size={15} />All nutrient targets
        </Link>
      </>}
      {isMacros && <>
        <div className={styles.split}>
          <MacroInput label="Protein" value={form.protein_pct} onChange={v => set("protein_pct", v)} />
          <MacroInput label="Carbs" value={form.carbs_pct} onChange={v => set("carbs_pct", v)} />
          <MacroInput label="Fat" value={form.fat_pct} onChange={v => set("fat_pct", v)} />
        </div>
        <div className={styles.bar} aria-hidden="true">
          {[form.protein_pct, form.carbs_pct, form.fat_pct].map((percent, i) =>
            <i key={i} style={{ flexGrow: Math.max(0, percent || 0) }} />)}
        </div>
        {Number.isFinite(macroSum) && <p role="status" className={macroSum === 100 ? styles.caption : styles.error}>
          {macroSum === 100 ? "100% of daily calories"
            : `${tidy(macroSum)}% total · ${macroSum > 100 ? "Reduce by" : "Add"} ${tidy(Math.abs(100 - macroSum))} percentage points.`}
        </p>}
      </>}
    </Card>
  );
  const goal = (
    <Card title="Weight Goal" icon="goal">
      <Row label="Weekly change" htmlFor="profile-rate" error={said(errors.rate)}
        note={rate ? weightGoalLabel(rate) : undefined}>
        <UnitField unit="kg" id="profile-rate" aria-label="Weekly change (kg)" value={rate}
          onValue={kg => set("weight_goal_kg_per_week", kg ?? NaN)}
          min={LIMITS.weeklyGoalKg[0]} max={LIMITS.weeklyGoalKg[1]} step={0.01} />
      </Row>
      <div className={styles.scale}>
        <input type="range" min={LIMITS.weeklyGoalKg[0]} max={LIMITS.weeklyGoalKg[1]} step={0.01}
          value={rate || 0} aria-label="Weekly weight goal"
          aria-valuetext={Number.isFinite(rate) ? `${rate} kg per week, ${weightGoalLabel(rate)}` : undefined}
          onChange={e => set("weight_goal_kg_per_week", Number(e.target.value))} />
        <div aria-hidden="true">
          <span>Lose</span>
          <strong>{Number.isNaN(rate) ? "—" : rate ? signed(rate) + " kg / week" : "Maintain"}</strong>
          <span>Gain</span>
        </div>
      </div>
      <Segment className={styles.presets} label="Weight goal presets" options={WEIGHT_GOAL_PRESETS}
        value={WEIGHT_GOAL_PRESETS.find(([preset]) => Math.abs(rate - preset) < 1e-6)?.[0]}
        onChange={preset => set("weight_goal_kg_per_week", preset)} />
    </Card>
  );
  const review = (
    <Card title="Review Profile" icon="guide">
      <dl className={styles.review}>
        {[
          ["Personal details", `${form.age} years · ${form.sex === "female" ? "Female" : "Male"} · ${form.height_cm} cm`],
          ["Activity", isCustomActivity ? "Custom" : ACTIVITY_LEVELS.find(level => level.key === form.activity_level)?.label],
          ["Additional activity", `${form.additional_activity_kcal} kcal`],
          ["Calorie target", isCustomActivity && form.calorie_target ? `${form.calorie_target} kcal` : "Automatic"],
          ["Thermic effect of food", form.tef_enabled ? "On" : "Off"],
          ["Nutrition mode", isMacros
            ? `Protein ${form.protein_pct}% · Carbs ${form.carbs_pct}% · Fat ${form.fat_pct}%`
            : NUTRITION_MODES.find(([key]) => key === mode)?.[1]],
          ["Weight goal", rate ? `${signed(rate)} kg / week` : "Maintain"],
        ].map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}
      </dl>
    </Card>
  );
  const steps = [personal, activity, nutrition, goal, review];

  const parts: PartInfo[] = [
    { part: "personal", name: "Body Details", fields: personal,
      note: [form.age > 0 && `${form.age} yr`, form.sex === "female" ? "Female" : "Male",
        form.height_cm > 0 && `${tidy(form.height_cm)} cm`].filter(Boolean).join(" · ") },
    { part: "activity", name: "Activity & Energy", fields: activity,
      note: isCustomActivity
        ? "Custom" + (form.calorie_target ? ` · ${form.calorie_target.toLocaleString("en-US")} kcal` : "")
        : ACTIVITY_LEVELS.find(level => level.key === form.activity_level)?.label ?? "" },
    { part: "goal", name: "Weight Goal", fields: goal, note: rate ? `${signed(rate)} kg / week` : "Maintain" },
    { part: "nutrition", name: "Nutrition Mode", fields: nutrition,
      note: isMacros ? "Macro split" : NUTRITION_MODES.find(([key]) => key === mode)?.[1] ?? "" },
  ];
  const editing = parts.find(({ part }) => part === sheet);
  const save = !localDiary && (
    <button type="button" className={styles.save}
      onClick={() => void flush()} disabled={pending || (isMacros && macroSum !== 100)}>
      {pending ? "Saving..." : "Save profile"}
    </button>
  );

  return (
    <div ref={root}
      data-unsaved={localDiary && dirty ? "" : undefined}
      onFocus={event => { if (event.target instanceof HTMLInputElement) lastField.current = event.target; }}
      onBlur={event => {
        if (localDiary && event.target instanceof HTMLInputElement && dirty && !feedback) void flush();
      }}
      onKeyDown={event => {
        if (localDiary && event.key === "Enter" && event.target instanceof HTMLInputElement) void flush();
      }}>
      <div className={styles.profile}>
        <header className={styles.toolbar} data-page-heading="">
          <h1 className="text-3xl font-bold">Profile</h1>
          {!guided && !phone && status}
          {phone ? <button type="button" className={sheets.edit} aria-label="Edit profile" aria-haspopup="dialog"
            onClick={() => setOpened("all")}>
            <DiaryIcon name="pencil" size={20} />
          </button> : localDiary && <button type="button" className={styles.secondary} onClick={() => goTo(0)}>
            <ProfileIcon name="guide" size={17} />Guided setup
          </button>}
          {save}
        </header>
        {phone && !guided && !sheet && status && <div className={sheets.status}>{status}</div>}

        {children?.(setOpened, phone && <section>
          <div data-section-bar="">
            <h2>My Profile</h2>
            {localDiary && <button type="button" onClick={() => goTo(0)}>Guided Setup</button>}
          </div>
          <PartList parts={parts} onOpen={setOpened} />
        </section>)}
        {!guided && !phone && <div className={styles.fields} data-profile-fields="">
          {personal}{activity}{goal}{nutrition}
        </div>}
      </div>

      {sheet === "all" && <ProfileSheet key="all" title="My Profile" onClose={close}
        foot={localDiary && <button type="button" data-sheet-action="" onClick={() => {
          setOpened(null);
          goTo(0);
        }}>Guided Setup</button>}>
        <PartList rows parts={parts} onOpen={setOpened} />
      </ProfileSheet>}
      {editing && <ProfileSheet key={editing.part} part={editing.part} title={editing.name}
        note={status || editing.note} onClose={close}
        foot={<button type="button" data-sheet-action="main" onClick={close}>Done</button>}>
        {editing.fields}
      </ProfileSheet>}

      {guided && <DialogFrame title="Guided Setup" icon={<ProfileIcon name="guide" size={20} />} size="narrow"
        onClose={() => goTo(null)} footer={<>
          <DialogButton onClick={() => goTo(step > 0 ? step - 1 : null)}>{step > 0 ? "Back" : "Skip"}</DialogButton>
          <DialogButton look="primary" icon="arrow" onClick={() => nextStep(step)}>
            {step === steps.length - 1 ? "Save profile" : step === steps.length - 2 ? "Review" : "Continue"}
          </DialogButton>
        </>}>
        <div className={`${styles.profile} ${styles.guide}`}>
          <div className={styles.progress} tabIndex={-1} ref={progress} role="group"
            aria-label={`Step ${step + 1} of ${steps.length}`}>
            <div aria-hidden="true">{steps.map((_, i) => <i key={i} data-complete={i <= step} />)}</div>
            <p className={styles.caption}>Step {step + 1} of {steps.length}</p>
            {status}
          </div>
          <Fragment key={step}>{steps[step]}</Fragment>
        </div>
      </DialogFrame>}
    </div>
  );
}

function signed(rate: number) {
  return (rate > 0 ? "+" : rate < 0 ? "−" : "") + Math.abs(rate);
}

function tidy(value: number) {
  return Math.round(value * 10) / 10;
}
