"use client";

import { useRef, type ComponentProps, type ReactElement, type ReactNode } from "react";
import { DiaryIcon } from "./DiaryIcon";
import styles from "./ModalOverlay.module.css";

/** The top of a phone sheet that has an icon or a way back. */
export function SheetTitle({ id, icon, back, note, over, children }: {
  id: string;
  icon?: ComponentProps<typeof DiaryIcon>["name"] | ReactElement;
  back?: () => void;
  note?: ReactNode;
  /** A control that lies over the name. */
  over?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className={styles.title}>
      {back ? (
        <button type="button" className={styles.back} aria-label="Back" onClick={back}>
          <DiaryIcon name="right" size={20} />
        </button>
      ) : icon && (
        <span className={styles.icon}>{typeof icon === "string" ? <DiaryIcon name={icon} size={20} /> : icon}</span>
      )}
      <div>
        <h2 id={id}>{children}</h2>
        {note && <small>{note}</small>}
        {over}
      </div>
    </div>
  );
}

/** The handle and close button of a phone sheet. Dragging the handle down
 *  closes it too. */
export function SheetControls({ onClose }: { onClose: () => void }) {
  const start = useRef<number | null>(null);

  function drag(event: React.PointerEvent<HTMLDivElement>, done = false) {
    if (start.current === null) return;
    const down = Math.max(0, event.clientY - start.current);
    const sheet = event.currentTarget.parentElement!;
    sheet.style.translate = done ? "" : `0 ${down}px`;
    if (!done) return;
    start.current = null;
    if (event.type === "pointerup" && down > 80) onClose();
  }

  return (
    <>
      <div
        className={styles.handle}
        aria-hidden="true"
        onPointerDown={(event) => {
          event.currentTarget.setPointerCapture(event.pointerId);
          start.current = event.clientY;
        }}
        onPointerMove={(event) => drag(event)}
        onPointerUp={(event) => drag(event, true)}
        onPointerCancel={(event) => drag(event, true)}
      />
      <button type="button" className={styles.close} aria-label="Close" onClick={onClose}>
        <svg aria-hidden="true" viewBox="0 0 24 24" width="18" height="18" fill="none"
          stroke="currentColor" strokeWidth="1.75" strokeLinecap="round">
          <path d="M6 6l12 12M18 6 6 18" />
        </svg>
      </button>
    </>
  );
}
