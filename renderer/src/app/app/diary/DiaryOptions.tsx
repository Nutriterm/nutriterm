"use client";

import { useEffect, useRef, useState } from "react";
import { usePhone } from "../usePhone";
import { DiaryIcon } from "./DiaryIcon";
import { trapTab } from "./ModalOverlay";
import { SheetControls } from "./SheetControls";
import styles from "./DiaryOptions.module.css";

/**
 * The buttons beside the diary's name. A phone keeps them in a sheet behind
 * one button. They stay mounted while it is closed, as the dialogs and
 * keyboard shortcuts they own do.
 */
export function DiaryOptions({ children }: { children: React.ReactNode }) {
  const phone = usePhone();
  const [asked, setOpen] = useState(false);
  const open = phone && asked;
  const sheet = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);

  function close() {
    button.current?.focus();
    setOpen(false);
  }

  useEffect(() => {
    if (!open) return;
    sheet.current?.focus();
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape" && !event.defaultPrevented) close();
      else if (event.key === "Tab") trapTab(event, sheet.current!);
    }
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [open]);

  // A dialog opened from a row takes the sheet's place, and hands focus back
  // to the button outside it. Undo and what unfolds here keep it open.
  function chosen(event: React.MouseEvent) {
    const row = (event.target as Element).closest("button, a");
    if (open && row && !row.closest("[data-modal-panel]") &&
        !row.matches("[aria-expanded], [data-stay]")) close();
  }

  return (
    <>
      {open && <div className={styles.backdrop} onClick={close} />}
      <div
        ref={sheet}
        className={styles.options}
        onClick={chosen}
        {...(open && { "data-open": "", role: "dialog", "aria-modal": true, "aria-label": "Diary options", tabIndex: -1 })}
      >
        {open && <div className={styles.title} aria-hidden="true">Diary Options</div>}
        {children}
        {open && <SheetControls onClose={close} />}
      </div>
      {phone && (
        <button
          ref={button}
          type="button"
          className={styles.more}
          aria-label="Diary options"
          aria-haspopup="dialog"
          aria-expanded={open}
          onClick={() => setOpen(true)}
        >
          <DiaryIcon name="more" size={22} />
        </button>
      )}
    </>
  );
}
