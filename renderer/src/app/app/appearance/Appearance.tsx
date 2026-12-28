"use client";

import { useSearchParams } from "next/navigation";
import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { setSetting } from "../settings/actions";
import { APPEARANCE_KEY, choices, defaults, resolveTheme, themeIds, themes, type Appearance } from "./options";
import styles from "./Appearance.module.css";

const Editor = createContext<{ open: (trigger: HTMLButtonElement) => void; current: Appearance } | null>(null);

export function AppearanceButton({ compact = false }: { compact?: boolean }) {
  const editor = useContext(Editor);
  if (!editor) return null;
  return (
    <button type="button" aria-haspopup="dialog" aria-label="Customize appearance"
      title="Customize appearance" onClick={event => editor.open(event.currentTarget)}
      className={compact ? styles.launch : styles.settings}>
      <svg width="17" height="17" viewBox="0 0 24 24" stroke="currentColor" fill="none"
        strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d="M3 17v4h4L21 7l-4-4L3 17Zm10-10 4 4M5 15l4 4" />
      </svg>
      <span>{compact ? "Appearance" : themes[editor.current.theme]}</span>
      {!compact && <span>Customize →</span>}
    </button>
  );
}

type Field = keyof typeof choices;
const labels: Record<Field, string> = {
  type: "Type", density: "Spacing", corners: "Corners", texture: "Texture", accent: "Accent",
};

function ThemeDialog({ trigger, draft, update, close, cancel, retry }: {
  trigger: HTMLButtonElement;
  draft: Appearance;
  update: (a: Appearance) => void;
  close: () => void;
  cancel: () => void;
  retry?: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const backdrop = useRef(false);
  function outside(event: React.MouseEvent<HTMLDialogElement>) {
    if (event.target !== event.currentTarget) return false;
    const rect = event.currentTarget.getBoundingClientRect();
    return event.clientX < rect.left || event.clientX >= rect.right ||
      event.clientY < rect.top || event.clientY >= rect.bottom;
  }
  useLayoutEffect(() => {
    const el = dialog.current!;
    el.showModal();
    // Anchor keyboard opens and pointer opens to the same control. The rail
    // moves to the top on narrow windows. Follow live typography previews too.
    function place() {
      // The web zoom control scales the whole document. Rects are in
      // viewport pixels, but dialog offsets are in local layout pixels.
      const scale = Number(document.documentElement.style.zoom) || 1;
      const rect = trigger.getBoundingClientRect();
      const bounds = {
        left: rect.left / scale, right: rect.right / scale,
        top: rect.top / scale, bottom: rect.bottom / scale,
      };
      const room = { clientWidth: innerWidth / scale, clientHeight: innerHeight / scale };
      el.style.setProperty("--available-height", room.clientHeight - 24 + "px");
      const w = el.offsetWidth, h = el.offsetHeight;
      const beside = bounds.right + 10 + w <= room.clientWidth - 12;
      const x = beside ? bounds.right + 10 : bounds.left;
      const y = beside ? bounds.bottom - h
        : bounds.bottom + 10 + h <= room.clientHeight - 12 ? bounds.bottom + 10
        : bounds.top - h - 10;
      const left = Math.max(12, Math.min(x, room.clientWidth - w - 12));
      const top = Math.max(12, Math.min(y, room.clientHeight - h - 12));
      el.style.setProperty("--anchor-x", left + "px");
      el.style.top = top + "px";
      el.style.transformOrigin = Math.max(0, Math.min(w, bounds.left - left)) + "px "
        + Math.max(0, Math.min(h, bounds.bottom - top)) + "px";
    }
    place();
    const size = new ResizeObserver(place);
    size.observe(el);
    size.observe(trigger);
    size.observe(document.documentElement);
    window.addEventListener("resize", place);
    return () => {
      size.disconnect();
      window.removeEventListener("resize", place);
      el.close();
      if (trigger.isConnected) trigger.focus({ preventScroll: true });
    };
  }, [trigger]);

  return (
    <dialog ref={dialog} aria-labelledby="theme-title" className={styles.sheet}
      onPointerDown={event => { backdrop.current = event.button === 0 && outside(event); }}
      onClick={event => {
        if (backdrop.current && outside(event)) close();
        backdrop.current = false;
      }}
      onCancel={event => { event.preventDefault(); close(); }}>
      <div className={styles.head}>
        <h2 id="theme-title">Appearance</h2>
        <button type="button" onClick={close} aria-label="Close appearance">×</button>
      </div>
      <div className={styles.scroll}>
        <fieldset className={styles.preset}>
          <legend>Theme</legend>
          <div className={styles.gallery}>
            {themeIds.map(id => (
              <label key={id} className={styles.option}>
                <input type="radio" name="theme" value={id} checked={draft.theme === id}
                  onChange={() => update({ ...defaults, theme: id })} />
                <span data-swatch={id} className={styles.swatch} aria-hidden="true">
                  <b>Aa</b>
                  <i /><i /><i />
                </span>
                <span>{themes[id]}</span>
              </label>
            ))}
          </div>
        </fieldset>
        {(Object.keys(choices) as Field[]).map(field => (
          <fieldset key={field} className={styles.group}>
            <legend>{labels[field]}</legend>
            <div>
              {Object.entries(choices[field]).map(([value, name]) => (
                <button type="button" key={value} aria-pressed={draft[field] === value}
                  onClick={() => update({ ...draft, [field]: value })}>
                  {field === "accent" && value !== "auto" &&
                    <i aria-hidden="true" style={{ background: `var(--tone-${value})` }} />}
                  {name}
                </button>
              ))}
            </div>
          </fieldset>
        ))}
        {retry ? (
          <p role="alert" className={styles.help}>Couldn’t save changes. <button type="button" onClick={retry}><u>Retry</u></button></p>
        ) : (
          <p className={styles.help}>Changes save automatically. Switching themes resets the controls.</p>
        )}
      </div>
      <footer className={styles.actions}>
        <button type="button" onClick={() => update(defaults)}>Reset</button>
        <button type="button" onClick={cancel}>Cancel</button>
        <button type="button" onClick={close}>Done</button>
      </footer>
    </dialog>
  );
}

// Keep one copy of the open diary mounted through live previews. Saved
// settings arrive with the server render, before the first paint.
export function AppAppearance({ saved, className, children }: {
  saved: Appearance;
  className: string;
  children: ReactNode;
}) {
  const themeParam = useSearchParams().get("theme");
  const linked = resolveTheme(themeParam);
  const [editor, setEditor] = useState<{
    trigger: HTMLButtonElement;
    before: Appearance;
    link: string | null;
    draft?: Appearance;
  } | null>(null);
  const [pending, setPending] = useState<Appearance | null>(null);
  const [failed, setFailed] = useState<Appearance | null>(null);
  // The layout is keyed by account. A fresh server render (e.g. a change
  // from another device) supersedes the acknowledged local preference.
  const [confirmed, setConfirmed] = useState({ base: saved, value: saved });
  if (confirmed.base !== saved) setConfirmed({ base: saved, value: saved });
  const active = editor?.draft ?? pending ?? (linked ? { ...defaults, theme: linked } : confirmed.value);

  // Allow another edit immediately. Serialize writes and keep just the
  // latest queued choice so an older response can't win over it.
  const queued = useRef<Appearance | null>(null);
  const writing = useRef(false);
  useEffect(() => () => { queued.current = null; }, []);

  function setLink(link: string | null) {
    const url = new URL(window.location.href);
    if (url.searchParams.get("theme") === link) return;
    if (link === null) url.searchParams.delete("theme");
    else url.searchParams.set("theme", link);
    window.history.replaceState(window.history.state, "", url);
  }
  async function save(next: Appearance) {
    setFailed(null);
    setPending(next);
    queued.current = next;
    if (writing.current) return;
    writing.current = true;
    while (queued.current) {
      const choice = queued.current;
      queued.current = null;
      try {
        await setSetting(APPEARANCE_KEY, JSON.stringify(choice));
        setConfirmed(previous => ({ ...previous, value: choice }));
      } catch {
        if (!queued.current) setFailed(choice);
      }
    }
    writing.current = false;
    setPending(null);
  }
  return (
    <Editor.Provider value={{ current: active, open: trigger => {
      setEditor({ trigger, before: pending ?? confirmed.value, link: themeParam });
    } }}>
      <div className={className} data-nutriterm="" data-theme={active.theme}
        data-type={active.type} data-density={active.density} data-corners={active.corners}
        data-texture={active.texture} data-accent={active.accent}>
        {children}
        {pending && <span role="status" className={styles.saving}>Saving theme…</span>}
        {failed && !editor && (
          <div className={styles.error} role="alert">
            Couldn’t save {themes[failed.theme]}.
            <button type="button" onClick={() => save(failed)}>Retry</button>
            <button type="button" onClick={() => setFailed(null)}>Dismiss</button>
          </div>
        )}
        {editor && <ThemeDialog trigger={editor.trigger} draft={active}
          retry={failed ? () => void save(failed) : undefined}
          update={draft => {
            setEditor({ ...editor, draft });
            setLink(null);
            void save(draft);
          }}
          close={() => setEditor(null)}
          cancel={() => {
            // Restore the entire opening preference, even if an earlier
            // automatic write is still pending. A URL preview is transient.
            if (editor.draft) {
              setLink(editor.link);
              void save(editor.before);
            }
            setEditor(null);
          }} />}
      </div>
    </Editor.Provider>
  );
}
