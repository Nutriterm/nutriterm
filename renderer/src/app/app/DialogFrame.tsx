import { createContext, useContext, useId, useLayoutEffect, useRef, type ComponentProps, type MouseEvent, type ReactNode, type RefObject } from "react";
import { DiaryIcon } from "./diary/DiaryIcon";
import { ModalOverlay } from "./diary/ModalOverlay";
import styles from "./DialogFrame.module.css";

/** Leaving a field can add a message, which would move the button away from
 *  under the pointer before its click. */
export const keepField = (event: MouseEvent) => event.preventDefault();

type IconName = ComponentProps<typeof DiaryIcon>["name"];

const Heading = createContext("");

type Panel = {
  size: "narrow" | "medium" | "wide";
  onClose: () => void;
  /** Keeps it open while something is being saved. */
  busy?: boolean;
  children: ReactNode;
};
type View = Omit<Panel, "size"> & { title: string; icon: ReactNode; footer: ReactNode };

/** A dialog that stays open while it goes from one view to another. */
export function DialogPanel({ size, onClose, busy, children }: Panel) {
  const id = useId();
  return (
    <ModalOverlay onClose={busy ? undefined : onClose} labelledBy={id} bare className={`${styles.frame} ${styles[size]}`}>
      <Heading value={id}>{children}</Heading>
    </ModalOverlay>
  );
}

/** Its title and buttons stay in sight while the rest scrolls. */
export function DialogView({ title, icon, onClose, busy, footer, children }: View) {
  return <>
    <header className={styles.title}>
      <span className={styles.icon}>{icon}</span>
      <h2 id={useContext(Heading)}>{title}</h2>
      <button type="button" className={styles.close} aria-label="Close" disabled={busy}
        onMouseDown={keepField} onClick={onClose}>
        <DiaryIcon name="close" size={17} />
      </button>
    </header>
    {children}
    <footer className={styles.footer}>{footer}</footer>
  </>;
}

/** A dialog with one view. */
export function DialogFrame({ size, ...view }: View & { size: Panel["size"] }) {
  return <DialogPanel size={size} onClose={view.onClose} busy={view.busy}><DialogView {...view} /></DialogPanel>;
}

/** `primary` carries the class the themes know a dialog's main button by. */
export function DialogButton({ look = "plain", icon, className = "", children, ...props }: ComponentProps<"button"> & {
  look?: "plain" | "primary" | "quiet" | "link";
  icon?: IconName;
}) {
  return (
    <button type="button" {...props}
      className={`${look === "primary" ? "bg-accent " : ""}${styles.button} ${styles[look]} ${className}`}>
      {icon && <DiaryIcon name={icon} />}{children}
    </button>
  );
}

/** The search box above a dialog's list. */
export function DialogSearch({ field, onValue, ...props }: Omit<ComponentProps<"input">, "onChange"> & {
  field: RefObject<HTMLInputElement | null>;
  value: string;
  onValue: (text: string) => void;
}) {
  return (
    <div className={styles.search}>
      <DiaryIcon name="search" size={18} />
      <input type="text" autoComplete="off" {...props} ref={field} onChange={event => onValue(event.target.value)} />
      {props.value && <button type="button" aria-label="Clear search" onClick={() => {
        onValue("");
        field.current?.focus();
      }}>
        <DiaryIcon name="close" size={15} />
      </button>}
    </div>
  );
}

/** The rows under a search box, from the top whenever they are `about`
 *  something else. */
export function DialogList({ about, children, ...props }: ComponentProps<"div"> & { about: string }) {
  const list = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => { list.current!.scrollTop = 0; }, [about]);
  return <div ref={list} {...props} className={`${styles.scroll} ${styles.list}`}>{children}</div>;
}

/** What a list shows instead of its rows. */
export function DialogEmpty({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className={styles.empty}>
      <DiaryIcon name="missing" size={26} />
      <h3 role="status">{title}</h3>
      {children}
    </div>
  );
}
