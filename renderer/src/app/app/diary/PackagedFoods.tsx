"use client";

import { useEffect, useRef, useState, type ReactNode } from "react";
import { local } from "../../../../local-desktop/diary";
import { localDiary } from "../installed/mode";
import { gtin } from "./Barcode";
import type { Portion } from "./portions";

/** A labelled product from Open Food Facts. It isn't in the diary until it is logged. */
export type PackagedFood = {
  gtin: string;
  description: string;
  brand: string;
  nutrients: Record<string, number>;
  default_portion: Portion;
  kcal: number | null;
  protein: number | null;
  carbs: number | null;
  fat: number | null;
};
type Library = { preparing: boolean; limited: boolean; foods: PackagedFood[] };
const nothing: Library = { preparing: false, limited: false, foods: [] };

const onlineLimit = "Open Food Facts limits requests. Try again in a minute.";
const onlineFailed = "Couldn’t reach Open Food Facts. Check your connection.";

/** The words as they are sent, or nothing if they can't be searched for. */
function searchWords(query: string) {
  const words = query.toLowerCase().replace(/[^\p{L}\p{M}\p{N}]+/gu, " ").trim();
  return localDiary && words.length > 1 && words.length <= 200 && /\p{L}/u.test(words) && !gtin(query) ? words : "";
}

/**
 * Products in the downloaded library, asked as someone types. It is a file on
 * the computer that has the diary. Undefined until it has answered.
 */
export function useLibraryFoods(query: string) {
  const [answer, setAnswer] = useState<Library & { query: string }>();
  const words = searchWords(query);
  useEffect(() => {
    if (!words) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function ask() {
      const next = await local<Library>("barcodeSearch", query, navigator.language).catch(() => nothing);
      if (!active) return;
      setAnswer({ ...next, query });
      // Its names are indexed once, after the download.
      if (next.preparing) timer = setTimeout(ask, 2000);
    }
    timer = setTimeout(ask, 120);
    return () => { active = false; clearTimeout(timer); };
  }, [query, words]);
  return !words ? nothing : answer?.query === query ? answer : undefined;
}

type Online = { state: "asking" | "limited" | "failed" } | { state: "found"; foods: PackagedFood[] };

/** Search online, which sends the words only when `search` is called. */
export function useOnlineFoods(query: string) {
  const words = searchWords(query);
  // The same words aren't sent twice while the search is open.
  const [answers, setAnswers] = useState<Record<string, Online>>({});
  const answer = words && Object.hasOwn(answers, words) ? answers[words] : undefined;
  const asking = useRef(false);
  async function search() {
    if (!words || asking.current || answer?.state === "found") return;
    const settle = (next: Online) => setAnswers(all => ({ ...all, [words]: next }));
    asking.current = true;
    settle({ state: "asking" });
    try {
      const foods = await local<PackagedFood[] | "limited">("barcodeOnlineSearch", words);
      settle(foods === "limited" ? { state: "limited" } : { state: "found", foods });
    } catch {
      settle({ state: "failed" });
    } finally {
      asking.current = false;
    }
  }
  return { words, answer, search };
}

/** What is below the other results: the button, and then its answer. */
export function OnlineFoods({ answer, search, children }: Pick<ReturnType<typeof useOnlineFoods>, "answer" | "search"> & {
  /** The foods that were found, as rows. */
  children?: ReactNode;
}) {
  // The button goes away while it searches, so the focus stays on this.
  const box = useRef<HTMLDivElement>(null);
  const state = answer?.state;
  const said = answer && {
    asking: "Searching online…", limited: onlineLimit, failed: onlineFailed,
    found: "Open Food Facts has no match with nutrition facts.",
  }[answer.state];
  return <div ref={box} tabIndex={-1} className="outline-none">
    {children ?? <div className="flex flex-col items-center gap-1.5 px-3 py-3 text-center">
      {said && <p role="status" className="text-sm text-text-dim">{said}</p>}
      {(!state || state === "limited" || state === "failed") && <button type="button" data-food-choice=""
        aria-describedby="online-words" onClick={() => {
          box.current?.focus({ preventScroll: true });
          void search();
        }}
        className="rounded-md border border-accent/40 px-3 py-1.5 text-sm text-accent transition-colors hover:bg-accent/10">
        {state ? "Try again" : "Search online"}
      </button>}
      {!state && <p id="online-words" className="text-xs text-text-dim">Sends only these words to Open Food Facts.</p>}
    </div>}
  </div>;
}
