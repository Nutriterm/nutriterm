"use client";

import { useEffect, useEffectEvent, useRef, useState } from "react";
import { formClosed } from "@/lib/unsaved";
import { usePhone } from "../usePhone";
import { SheetControls } from "./SheetControls";
import styles from "./ModalOverlay.module.css";

// Shared shell for the app's pop-ups (food search, create food,
// activity search, the report dialog stacked on the food search, the
// entry editor, the diary's confirmations, the target editors and the
// recovery codes). It makes each one a real modal dialog for keyboard
// and screen reader users:
//   - role="dialog" + aria-modal, named by the dialog's heading;
//   - Tab / Shift+Tab cycle inside the panel instead of walking into
//     the page behind the backdrop;
//   - Escape closes, and only the topmost dialog when one is stacked
//     inside another. A control inside that uses Escape itself (an
//     open listbox) calls preventDefault, and the dialog stays;
//   - on close, focus goes back to the control that opened it.

const FOCUSABLE = [
  "a[href]",
  "button:not([disabled])",
  'input:not([disabled]):not([type="hidden"])',
  "select:not([disabled])",
  "textarea:not([disabled])",
  '[tabindex]:not([tabindex="-1"])',
].join(",");

// Panels currently open, so a stacked dialog knows it's on top.
const openPanels = new Set<HTMLElement>();
// Where each open panel hands focus back to. A dialog that replaces
// another (food search → create food) was opened from a button that
// disappears with the first one, so it falls back to that one's opener.
const openerOf = new WeakMap<HTMLElement, HTMLElement | null>();

type Opener = { direct: HTMLElement | null; inherited: HTMLElement | null };

function captureOpener(): Opener {
  if (typeof document === "undefined") return { direct: null, inherited: null };
  const active = document.activeElement;
  if (!(active instanceof HTMLElement) || active === document.body) {
    return { direct: null, inherited: null };
  }
  const host = active.closest<HTMLElement>("[data-modal-panel]");
  return { direct: active, inherited: host ? (openerOf.get(host) ?? null) : null };
}

function isTopmost(panel: HTMLElement): boolean {
  for (const other of openPanels) {
    if (other !== panel && panel.contains(other)) return false;
  }
  return true;
}

export function trapTab(e: KeyboardEvent, panel: HTMLElement) {
  const items = Array.from(panel.querySelectorAll<HTMLElement>(FOCUSABLE));
  const active = document.activeElement;
  if (items.length === 0) {
    e.preventDefault();
    panel.focus();
    return;
  }
  const first = items[0];
  const last = items[items.length - 1];
  const outside = !panel.contains(active) || active === panel;
  if (e.shiftKey) {
    if (outside || active === first) {
      e.preventDefault();
      last.focus();
    }
  } else if (outside || active === last) {
    e.preventDefault();
    first.focus();
  }
}

export function ModalOverlay({
  children,
  onClose,
  labelledBy,
  label,
  className,
  bare = false,
}: {
  children: React.ReactNode;
  /** Escape and a click on the backdrop call this. Leave it out for a
   *  dialog that has to be answered with one of its own buttons. */
  onClose?: () => void;
  /** id of the dialog's visible heading. */
  labelledBy?: string;
  /** Name for a dialog whose heading has no id of its own. */
  label?: string;
  /** Extra classes for the panel (width, scrolling). */
  className?: string;
  /** No padding on the panel, for dialogs that draw their own
   *  header bar and body. */
  bare?: boolean;
}) {
  const panelRef = useRef<HTMLDivElement>(null);
  // Read during the first render, before anything inside the dialog
  // takes focus: autoFocus fires at commit, ahead of every effect.
  const [opener] = useState(captureOpener);
  const phone = usePhone();
  const overlay = useRef<HTMLDivElement>(null);

  // A phone lays its keyboard over the page, and may move the page behind it.
  // The sheet stays in what is left.
  useEffect(() => {
    const view = window.visualViewport;
    if (!phone || !view) return;
    function fit() {
      const { height, offsetTop: top, scale } = view!;
      const covered = scale > 1.01 ? 0 : window.innerHeight - height - top;
      // A few pixels are only the browser's own bars.
      overlay.current?.style.setProperty("--keyboard", (covered > 60 ? covered : 0) + "px");
      overlay.current?.style.setProperty("--hidden", (covered > 60 ? top : 0) + "px");
    }
    fit();
    view.addEventListener("resize", fit);
    view.addEventListener("scroll", fit);
    return () => {
      view.removeEventListener("resize", fit);
      view.removeEventListener("scroll", fit);
    };
  }, [phone]);

  // One listener for as long as the dialog is open. Replacing it on a new
  // onClose lost an Escape pressed just as a save finished.
  const onKey = useEffectEvent((e: KeyboardEvent) => {
    const panel = panelRef.current;
    if (!panel || !isTopmost(panel)) return;
    if (e.key === "Escape") {
      if (!e.defaultPrevented) onClose?.();
    } else if (e.key === "Tab") trapTab(e, panel);
  });
  useEffect(() => {
    const listen = (e: KeyboardEvent) => onKey(e);
    document.addEventListener("keydown", listen);
    return () => document.removeEventListener("keydown", listen);
  }, []);

  useEffect(() => {
    const panel = panelRef.current;
    if (!panel) return;
    openPanels.add(panel);
    openerOf.set(panel, opener.inherited ?? opener.direct);
    // The dialog's content may focus a field itself; otherwise start
    // on the panel so the next Tab lands inside it.
    if (!panel.contains(document.activeElement)) panel.focus();
    return () => {
      openPanels.delete(panel);
      formClosed();
      // Only when closing dropped focus to the body: if the next
      // dialog (or anything else) already took it, leave it there.
      const active = document.activeElement;
      if (active && active !== document.body) return;
      const target = opener.direct?.isConnected
        ? opener.direct
        : opener.inherited;
      target?.focus();
    };
  }, [opener]);

  return (
    <div ref={overlay} className={`fixed inset-0 z-50 flex items-center justify-center p-4 ${styles.overlay}`}>
      <div
        className={`absolute inset-0 bg-background/80 backdrop-blur-sm ${styles.backdrop}`}
        onClick={onClose}
      />
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={labelledBy}
        aria-label={labelledBy ? undefined : label}
        tabIndex={-1}
        data-modal-panel=""
        className={`relative rounded-xl border border-border bg-surface shadow-2xl focus:outline-none ${styles.panel} ${bare ? "" : "p-6 " + styles.plain} ${className ?? ""}`}
      >
        {children}
        {phone && onClose && <SheetControls onClose={onClose} />}
      </div>
    </div>
  );
}
