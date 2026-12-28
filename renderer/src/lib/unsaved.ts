import { useEffect, useLayoutEffect, useRef, useState, type TransitionStartFunction } from "react";

// What has been typed but not saved yet. Leaving a day, a view or the app
// first asks every open editor to save. One that can't answers false, and
// the user stays where they are with the text still in its field.
type Save = () => Promise<boolean>;
type Field = () => HTMLElement | null | undefined;
type Editor = { save: Save; show: () => void };
const editors = new Set<Editor>();
const writes = new Set<Promise<unknown>>();

export function unsaved() { return editors.size + writes.size > 0; }
const changed = () => window.dispatchEvent(new CustomEvent("nutriterm-unsaved", { detail: unsaved() }));

/** Save every open editor. False if one still holds text it couldn't save.
 *  The first of those gets the focus. */
export async function flushEdits() {
  let refused: Editor | undefined;
  for (const editor of [...editors]) if (!await editor.save()) refused ??= editor;
  refused?.show();
  return !refused;
}

let goes: () => void;
let going: Promise<void>;
const stays = () => { going = new Promise(resolve => { goes = resolve; }); };
stays();
/** Wait for `turn`. While the page is going away, only for what `must`
 *  come first, as the other answers would arrive too late. */
export const inTurn = (turn: Promise<unknown>, must: Promise<unknown>) =>
  Promise.race([turn, going.then(() => must)]);

/** The same for a page that is going away: all at once, as nobody waits for
 *  one after the other. */
async function sendEdits() {
  const open = [...editors];
  const saved = await Promise.all(open.map(editor => editor.save()));
  open[saved.indexOf(false)]?.show();
}

let asked = 0;
/** Go to another day or view once everything typed is saved, at once if
 *  nothing is open. Only the latest place asked for counts. */
export function leave(go: () => void, stay?: () => void) {
  const id = ++asked;
  wanted = undefined;
  if (!editors.size) return go();
  void flushEdits().then(saved => {
    if (id !== asked) return;
    if (saved) go();
    else stay?.();
  });
}

/** Closing the app waits for a write in progress. Changing the day doesn't. */
export function writing<T>(write: Promise<T>) {
  writes.add(write);
  changed();
  const done = () => {
    writes.delete(write);
    changed();
    setTimeout(openWanted); // By then the page is reading it back.
  };
  write.then(done, done);
  return write;
}

/** False if one of them failed, so its message can still be read. */
export async function settled() {
  let saved = true;
  while (writes.size) {
    const results = await Promise.allSettled(writes);
    if (results.some(result => result.status === "rejected")) saved = false;
  }
  return saved;
}

/** Saves the browser host never answered, by what they asked for. The same
 *  save asked for again carries the same id, so the host makes it once. */
export const unanswered = new Map<string, string>();

/** The same food or activity added from a newly opened form is another one.
 *  A pour has no form, and stays the same one until it is answered. */
export function formClosed(form: "dialog" | "activity" = "dialog") {
  const sent = form === "activity" ? /^\["addActivity"/
    : /^\["(addDiaryEntry|addQuickCalories|createCustomFood|addActivityFromCatalog|kitchen\w+)"/;
  for (const save of unanswered.keys()) if (sent.test(save)) unanswered.delete(save);
}

/** Registers an editor while it holds a change. Returns its latest save.
 *  `field` is where the user is taken when it can't be saved. */
export function useUnsaved(edited: boolean, save: Save, field: Field) {
  const latest = useRef(save);
  useLayoutEffect(() => { latest.current = save; });
  const wanted = useRef(false);
  const [, draw] = useState(0);
  const [editor] = useState(() => ({
    save: () => latest.current(),
    show() {
      wanted.current = true;
      draw(n => n + 1);
    },
  }));
  // After drawing, as a field that closed for its save is only back then.
  useEffect(() => {
    if (!wanted.current) return;
    const el = field();
    el?.focus();
    // One that is disabled during its save gets the focus afterwards.
    wanted.current = el instanceof HTMLInputElement && el.disabled;
  });
  useLayoutEffect(() => {
    if (!edited) return;
    editors.add(editor);
    changed();
    return () => {
      editors.delete(editor);
      changed();
    };
  }, [edited, editor]);
  return editor.save;
}

/** The same for an editor that closes once saved. Enter, a blur and leaving
 *  can all ask at once, and must not add a meal or an activity twice. */
export function useSaveOnce(edited: boolean, save: Save, field: Field) {
  const running = useRef<Promise<boolean> | null>(null);
  useLayoutEffect(() => { running.current = null; }, [edited]);
  return useUnsaved(edited, () => {
    if (!edited) return save(); // Only closes it.
    return running.current ??= save().then(saved => {
      if (!saved) running.current = null;
      return saved;
    });
  }, field);
}

/** Run a save in a transition and answer whether it worked. The transition
 *  lasts until the page has the result, so an optimistic value stays up. */
export function attempt(start: TransitionStartFunction, save: Save, refresh: () => unknown) {
  return new Promise<boolean>(resolve => start(async () => {
    const saved = await save().catch(() => false); // Leaving waits for an answer.
    resolve(saved);
    if (saved) await refresh();
  }));
}

// The page numbers its reads. It is behind until the last one is on screen.
let asking = 0;
let showing = 0;
let wanted: (() => void) | undefined;
export function pageReads(read: number) { asking = read; }
export function pageShows(read: number) {
  showing = read;
  openWanted();
}
function openWanted() {
  if (writes.size || showing !== asking) return;
  const open = wanted;
  wanted = undefined;
  open?.();
}

/** Open something once the page shows everything saved so far. On an older
 *  value it would take the user's own save for another program's. Anything
 *  clicked, typed or navigated to in the meantime drops it. */
export function whenRead(open: () => void) {
  wanted = open;
  openWanted();
}

/** The same with the values of that moment. An editor that only depends on
 *  its own save says whether that is still `saving`. */
export function useWhenRead<T extends unknown[]>(open: (...at: T) => void, saving = true) {
  const latest = useRef(open);
  useLayoutEffect(() => { latest.current = open; });
  return (...at: T) => saving ? whenRead(() => latest.current(...at)) : open(...at);
}

if (typeof window !== "undefined") {
  const drop = () => { wanted = undefined; };
  window.addEventListener("mousedown", drop, true);
  window.addEventListener("keydown", drop, true);
  let sent = false; // Since the last key.
  window.addEventListener("input", () => { sent = false; }, true);
  const goesAway = () => {
    goes();
    setTimeout(stays); // Someone can still choose to stay, or come back.
  };
  window.addEventListener("beforeunload", event => {
    // Behind the unlock screen there is nobody to ask.
    if (document.body.hidden) return;
    // The browser host also sends one to find out whether it may reload. It
    // can't while a save waits for its answer.
    const open = event.isTrusted ? editors.size : unsaved();
    if (event.isTrusted && window.nutritermWeb) {
      goesAway();
      void sendEdits();
      sent = true;
    } else if (event.isTrusted) void flushEdits();
    if (!open) return;
    event.preventDefault();
    event.returnValue = true;
  });
  // A phone doesn't ask, and has no event before this one. Elsewhere all has
  // been sent, and a second save would replace what the first one must not.
  window.addEventListener("pagehide", () => {
    if (!window.nutritermWeb || document.body.hidden) return;
    goesAway();
    if (!sent) void sendEdits();
  });
}
