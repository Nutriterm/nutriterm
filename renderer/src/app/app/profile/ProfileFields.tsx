import { useId, useState, type ComponentProps, type CSSProperties, type ReactNode } from "react";
import { useTargetInput } from "../nutrients/useTargetInput";
import { NumberField, NumberInput } from "../NumberInput";
import { cmToFeetInches, feetInchesToCm } from "@/lib/nutrition";
import { ProfileIcon } from "./ProfileIcon";
import styles from "./Profile.module.css";

export type MacroTarget = {
  id: string; // USDA nutrient id
  name: string;
  unit: string;
  defaultRda: number | null;
  defaultUl: number | null;
  currentRda: number | null;
  currentUl: number | null;
};

export function Card({ title, icon, children }: {
  title: string;
  icon: ComponentProps<typeof ProfileIcon>["name"];
  children: ReactNode;
}) {
  return (
    <section className={styles.card} data-card={icon}>
      <h2 className={styles.title}><ProfileIcon name={icon} />{title}</h2>
      {children}
    </section>
  );
}

// A row holds either one control, which `htmlFor` ties the label to, or
// several, which then take the label as the name of their group.
export function Row({ label, htmlFor, note, error, children }: {
  label: string;
  htmlFor?: string;
  note?: ReactNode;
  error?: string;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <div className={styles.row} role={htmlFor ? undefined : "group"} aria-labelledby={htmlFor ? undefined : id}>
      <div>
        {htmlFor ? <label htmlFor={htmlFor}>{label}</label> : <span id={id}>{label}</span>}
        {note && <small>{note}</small>}
      </div>
      <div className={styles.control}>{children}</div>
      {error && <p className={styles.error}>{error}</p>}
    </div>
  );
}

/** A number with its unit in the same box. */
export function UnitField({ unit, ...props }: ComponentProps<typeof NumberField> & { unit: string }) {
  return (
    <span className={styles.number} style={{ "--unit": unit.length + "ch" } as CSSProperties}>
      <NumberField {...props} />
      <span aria-hidden="true">{unit}</span>
    </span>
  );
}

/** Buttons of which one is on. */
export function Segment<T extends string | number>({ value, options, onChange, className = "", label }: {
  value: T | undefined;
  options: readonly (readonly [T, string])[];
  onChange: (value: T) => void;
  className?: string;
  label?: string;
}) {
  return (
    <div className={`${styles.segment} ${className}`} role={label ? "group" : undefined} aria-label={label}>
      {options.map(([key, text]) => (
        <button key={key} type="button" aria-pressed={key === value} onClick={() => onChange(key)}>{text}</button>
      ))}
    </div>
  );
}

/** Zero means not set for a height, an age or a calorie target. */
export function orBlank(value: number | null) {
  return value === 0 ? null : value;
}

export function ImperialHeight({ cm, onChange }: { cm: number; onChange: (cm: number) => void }) {
  // Hold both parts, so one that can't be read yet doesn't blank the other.
  const [height, setHeight] = useState<{ cm: number; feet: number | null; inches: number | null }>();
  const { feet, inches } = height && Object.is(height.cm, cm) ? height : cmToFeetInches(cm || 0);
  function put(feet: number | null, inches: number | null) {
    const cm = feetInchesToCm(feet ?? 0, inches ?? 0);
    setHeight({ cm, feet, inches });
    onChange(cm);
  }
  return <>
    <UnitField unit="ft" aria-label="Feet" value={orBlank(feet)} onValue={feet => put(feet, inches)} min={1} max={9} />
    <UnitField unit="in" aria-label="Inches" value={orBlank(inches)} onValue={inches => put(feet, inches)} min={0} max={11} />
  </>;
}

export function MacroInput({ label, value, onChange }: {
  label: string;
  value: number;
  onChange: (value: number) => void;
}) {
  return (
    <label>
      {label}
      <UnitField unit="%" aria-label={label + " %"} value={value} min={0} max={100}
        onValue={percent => onChange(percent ?? NaN)} />
    </label>
  );
}

export function MacroTargetRow({ target }: { target: MacroTarget }) {
  const {
    rda, ul, isPending, rdaIsCustom, ulIsCustom,
    anyCustom, resetBoth, failed, retry,
  } = useTargetInput(target);

  return (
    <div className={styles.targetRow} data-pending={isPending || undefined}>
      <span>
        {target.name} <small>({target.unit})</small>
        {failed && <button type="button" data-unsaved=""
          onMouseDown={e => e.preventDefault()} disabled={isPending} onClick={() => void retry()}>Unsaved · {failed}</button>}
      </span>
      {([
        [rda, "target", target.defaultRda, rdaIsCustom],
        [ul, "upper limit", target.defaultUl, ulIsCustom],
      ] as const).map(([input, name, usual, custom]) => (
        <NumberInput
          key={name}
          {...input.props}
          onKeyDown={(e) => e.key === "Enter" && void input.commit()}
          step="any"
          min="0"
          placeholder="—"
          aria-label={`${target.name} ${name}`}
          title={usual !== null ? `default ${usual} ${target.unit}` : "no default"}
          data-custom={custom || undefined}
        />
      ))}
      {anyCustom && (
        <button type="button" onClick={resetBoth} aria-label={`Reset ${target.name} to defaults`} title="Reset to defaults">
          ↺
        </button>
      )}
    </div>
  );
}
