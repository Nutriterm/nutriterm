import { useId, type ComponentProps, type CSSProperties, type ReactNode } from "react";
import { NumberInput } from "../NumberInput";
import { activityIcon, DiaryIcon } from "./DiaryIcon";
import styles from "./ActivityFields.module.css";

/** Beside the title of a dialog about activities. */
export const activityHeading = <span className={styles.heading}><DiaryIcon name="pulse" size={20} /></span>;

export function ActivityPicture({ name }: { name: string }) {
  const icon = activityIcon(name);
  return <span className={styles.picture} data-sport={icon}><DiaryIcon name={icon} size={21} /></span>;
}

/** The body of a dialog that adds or edits an activity. */
export function ActivityForm({ children, ...props }: ComponentProps<"form">) {
  return (
    <form {...props} className={styles.form} onKeyDown={event => {
      // A held Enter may not send it again and again.
      if (event.key === "Enter" && event.repeat) event.preventDefault();
    }}>
      {children}
    </form>
  );
}

export function ActivityName(props: ComponentProps<"input">) {
  return <label className={styles.name}>Activity name<input type="text" required autoComplete="off" {...props} /></label>;
}

export function ActivityNumber({ label, unit, ...props }: ComponentProps<typeof NumberInput> & {
  label: string;
  unit: string;
}) {
  const id = useId();
  return (
    <div className={styles.number} style={{ "--unit": unit.length + "ch" } as CSSProperties}>
      <label htmlFor={id}>{label}</label>
      <NumberInput id={id} step={1} required {...props} />
      <span aria-hidden="true">{unit}</span>
    </div>
  );
}

export function ActivityCheck({ children, ...props }: ComponentProps<"input">) {
  return <label className={styles.check}><input type="checkbox" {...props} />{children}</label>;
}

export function ActivityError({ children }: { children: ReactNode }) {
  return children ? <p role="alert" className={styles.error}>{children}</p> : null;
}
