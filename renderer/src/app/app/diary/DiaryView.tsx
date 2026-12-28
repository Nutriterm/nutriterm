"use client";

import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { localIsoDate } from "@/lib/iso-date";
import { leave } from "@/lib/unsaved";
import { usePendingFoods } from "../../../../local-desktop/edits";
import styles from "./DiaryView.module.css";
import { EnergyTile } from "./EnergyTile";
import { CalendarPicker } from "../CalendarPicker";
import { NutrientSidebar } from "./NutrientSidebar";
import { NutrientTargetEditor } from "../nutrients/NutrientTargetEditor";
import { CalorieTargetPrompt } from "../CalorieTargetPrompt";
import { DayOverview } from "./DayOverview";
import { ActivitiesSection } from "./ActivitiesSection";
import { AddFoodButton, DayActionsMenu } from "./DiaryActions";
import { DiaryMealsBoard } from "./DragDrop";
import { MealsHeading } from "./MealsHeading";
import { DiaryOptions } from "./DiaryOptions";
import type { DiaryDaySnapshot } from "@/lib/db/diary-day-snapshot";

type Props = {
  initialSnapshot: DiaryDaySnapshot;
  defaultToToday?: boolean;
  interaction?: React.ComponentType<DiaryInteractionProps>;
  tools?: React.ComponentType<{ date: string; snapshot: DiaryDaySnapshot }>;
  editActivity?: React.ComponentProps<typeof ActivitiesSection>["editActivity"];
};

export type DiaryInteractionProps = {
  snapshot: DiaryDaySnapshot;
  changingDay: boolean;
  onDateChange: (date: string) => void;
  children: React.ReactNode;
};

function PlainDiary({ children }: DiaryInteractionProps) { return <>{children}</>; }

type CacheEntry = {
  snapshot?: DiaryDaySnapshot;
  fetchedAt: number;
  request?: symbol;
  failed?: boolean;
};

/** How long a cached day stays fresh before the next view triggers a
 *  background refetch. 30 s keeps cross-surface edits visible within a
 *  reasonable window without thrashing /api/diary/day on rapid scrubbing. */
const CACHE_TTL_MS = 30_000;

// Enough room to move a week in either direction. Never evict the open
// day or an in-flight request. Recheck the limit when each request settles.
const CACHE_DAYS = 15;
type DiaryState = { selectedDate: string; cache: Map<string, CacheEntry> };

function storeDay(state: DiaryState, date: string, entry: CacheEntry): DiaryState {
  const cache = new Map(state.cache);
  cache.delete(date);
  cache.set(date, entry);
  for (const [key, value] of cache) {
    if (cache.size <= CACHE_DAYS) break;
    if (key !== state.selectedDate && !value.request) cache.delete(key);
  }
  return { ...state, cache };
}

/**
 * Client-side host for the entire diary view. Owns the selected-date
 * state + a per-date snapshot cache so day-switching is a local state
 * change (sub-ms cache hit) instead of a full Server Component
 * re-render. Children read everything from the cached snapshot —
 * nothing branches on the SC-supplied initialSnapshot once we're
 * mounted, so the SC roundtrip is only paid once per page load.
 *
 * URL sync: we mirror selectedDate into the URL with
 * `window.history.pushState`. Next.js (14.1+) folds pushState into its
 * router state, so useSearchParams and `router.refresh()` follow the
 * new URL, but nothing is fetched: the page's Server Component isn't
 * rendered again for a day switch (it used to be, via router.push,
 * building the whole day a second time next to /api/diary/day).
 * Each switch is a history entry, so back/forward step through the
 * visited dates; the popstate listener below shows the date the URL
 * now names.
 *
 * Mutation flow: Server Actions still call router.refresh(), which
 * makes Next.js refetch the parent Server Component for the current
 * URL. The new initialSnapshot lands here and is copied into the
 * cache for the SC's date. URL == selectedDate, so the refresh always
 * lands on the right entry — no per-call-site changes were needed in
 * DiaryActions / DragDrop / ActivitiesSection / NutrientTargetEditor.
 */
export function DiaryView({ initialSnapshot, defaultToToday = false, tools: Tools, editActivity,
  interaction: Interaction = PlainDiary }: Props) {
  // The date the server picked when the page was opened without one
  // (today in the user's timezone): where back lands on that first URL.
  const [landingDate] = useState(initialSnapshot.date);

  // Per-date snapshot cache lives in state so the displayed row can
  // be derived from it during render without poking at refs (the
  // react-hooks/refs lint rule forbids that). Each mutation creates
  // a new Map so React sees a different identity and re-renders.
  const [{ selectedDate, cache }, setDiary] = useState<DiaryState>(() => ({
    selectedDate: initialSnapshot.date,
    cache: new Map([
      [initialSnapshot.date, { snapshot: initialSnapshot, fetchedAt: Date.now() }],
    ]),
  }));

  // "Adjust state when a prop changes" pattern (React docs): when the
  // SC re-renders with a fresh initialSnapshot — e.g. mutation +
  // router.refresh, or browser back/forward into a previously-cached
  // route — we copy it into the cache here, on render. That's the
  // recommended alternative to a useEffect that mirrors a prop into
  // state, which the react-hooks/set-state-in-effect rule flags.
  const [lastInitial, setLastInitial] = useState(initialSnapshot);
  if (initialSnapshot !== lastInitial) {
    setLastInitial(initialSnapshot);
    setDiary((prev) => {
      // A write can affect multiple days (copy, targets, carried weight).
      // If the user has already navigated away, keep their newer selection.
      const next = new Map<string, CacheEntry>();
      const selected = prev.cache.get(prev.selectedDate);
      if (selected) next.set(prev.selectedDate, selected);
      next.set(initialSnapshot.date, {
        snapshot: initialSnapshot,
        fetchedAt: Date.now(),
      });
      return { ...prev, cache: next };
    });
  }

  // Fetches currently in flight, keyed by date — guards against
  // duplicate /api/diary/day requests when the user rapidly hovers +
  // clicks the same arrow. Refs (vs. state) are fine here because we
  // only read this from event handlers / async callbacks, never
  // during render.
  const inflightRef = useRef(new Map<string, DiaryDaySnapshot>());

  const fetchDay = useCallback(async (date: string) => {
    // A discarded prefetch from before router.refresh must never block a
    // fresh read, or delete the newer request when the old one finishes.
    const inflight = inflightRef.current;
    if (inflight.get(date) === initialSnapshot) return;
    inflight.set(date, initialSnapshot);
    // A server render after a write replaces the entry and its request.
    // Only publish results while this read still owns the cache entry.
    const request = Symbol();
    setDiary((prev) => storeDay(prev, date, {
      fetchedAt: 0, ...prev.cache.get(date), request, failed: false,
    }));
    try {
      const res = await fetch(`/api/diary/day?date=${date}`, {
        credentials: "include",
      });
      if (!res.ok) throw new Error("Day unavailable");
      const snapshot = (await res.json()) as DiaryDaySnapshot;
      if (snapshot.date !== date) throw new Error("Day mismatch");
      const fetchedAt = Date.now();
      setDiary((prev) => {
        if (prev.cache.get(date)?.request !== request) return prev;
        return storeDay(prev, date, { snapshot, fetchedAt });
      });
    } catch {
      setDiary((prev) => {
        const entry = prev.cache.get(date);
        if (entry?.request !== request) return prev;
        return storeDay(prev, date, { snapshot: entry.snapshot, fetchedAt: 0, failed: true });
      });
    } finally {
      if (inflight.get(date) === initialSnapshot) inflight.delete(date);
    }
  }, [initialSnapshot]);

  // Fetch a day unless the cache holds a fresh copy (the view renders
  // from whatever the cache has meanwhile).
  const fetchIfStale = useCallback(
    (date: string) => {
      const entry = cache.get(date);
      const isStale = !entry?.snapshot || entry.failed || Date.now() - entry.fetchedAt > CACHE_TTL_MS;
      if (isStale) void fetchDay(date);
    },
    [fetchDay, cache],
  );

  // Saving what was typed renews the cache before the day changes.
  const latestFetch = useRef(fetchIfStale);
  useLayoutEffect(() => { latestFetch.current = fetchIfStale; }, [fetchIfStale]);

  const setDate = useCallback(
    (newDate: string, replace = false) => {
      if (newDate === selectedDate) return;
      leave(() => {
        setDiary((prev) => ({ ...prev, selectedDate: newDate }));
        // The URL names the visible date, for deep links, back/forward and
        // mutations' router.refresh(); pushState doesn't scroll and doesn't
        // fetch the page (see the comment above DiaryView).
        const url = new URL(window.location.href);
        url.searchParams.set("date", newDate);
        if (replace) window.history.replaceState(null, "", url);
        else window.history.pushState(null, "", url);
        latestFetch.current(newDate);
      });
    },
    [selectedDate],
  );

  // On a fresh login the server may have used UTC before TzCookie ran.
  // Correct the implicit day before the controls become interactive. Use
  // normal navigation's read-only loading state and keep back history clean.
  const checkedLanding = useRef(false);
  useLayoutEffect(() => {
    if (checkedLanding.current) return;
    checkedLanding.current = true;
    if (defaultToToday && !new URLSearchParams(window.location.search).has("date")) {
      setDate(localIsoDate(new Date()), true);
    }
  }, [defaultToToday, setDate]);

  // Back/forward between the dates pushed above: Next.js restores its
  // router state without fetching anything, so show the URL's date here.
  useEffect(() => {
    const onPopState = () => {
      const date =
        new URLSearchParams(window.location.search).get("date") ?? landingDate;
      setDiary((prev) => ({ ...prev, selectedDate: date }));
      fetchIfStale(date);
    };
    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
  }, [landingDate, fetchIfStale]);

  // One request per hover. This used to router.prefetch() the page as
  // well, but /app/diary is dynamic with no loading.js, so Next keeps no
  // client copy of it: the prefetch was a second request through the
  // proxy (its auth, MFA and terms lookups) that the click didn't use.
  // The click renders from this cache.
  const prefetch = fetchIfStale;

  // Keep the last day visible during navigation. Only the requested
  // day's own data may be edited. The calendar stays live throughout.
  const selected = cache.get(selectedDate);
  const [lastShown, setLastShown] = useState(initialSnapshot);
  const snapshot = selected?.snapshot ?? lastShown;
  if (snapshot !== lastShown) setLastShown(snapshot);
  const changingDay = !selected?.snapshot;
  const shown = usePendingFoods(snapshot);
  const { date, allMeals, meals, waterMl, waterTargetMl, weightOnDate, activities,
    nutrientSummary, targetEditorRows } = shown;
  return (
    <Interaction snapshot={snapshot} changingDay={changingDay} onDateChange={setDate}>
    <div>
      <div className={styles.heading} data-diary-heading="" data-page-heading="">
        <div className={`flex flex-wrap items-center gap-2 min-w-0 ${styles.actions}`}>
          <h1 className="font-bold mr-3">Diary</h1>
          <DiaryOptions>
            {!changingDay && (
              <div key={date} className="contents">
                <AddFoodButton date={date} meals={allMeals} />
                <DayActionsMenu date={date} revision={snapshot.revision} />
                {Tools && <Tools date={date} snapshot={snapshot} />}
              </div>
            )}
          </DiaryOptions>
        </div>
        <div className="flex items-center justify-end min-w-0 ml-auto">
          <CalendarPicker
            date={selectedDate}
            basePath="/app/diary"
            onDateChange={setDate}
            onPrefetch={prefetch}
          />
        </div>
      </div>

      {selected?.failed ? (
        <div role="alert" className="mb-4 text-sm">
          Couldn’t load {selectedDate}. {changingDay ? <>Showing {date} read-only.</> : "Showing the last saved copy."}{" "}
          <button type="button" className="underline" onClick={() => void fetchDay(selectedDate)}>Retry</button>
        </div>
      ) : changingDay && (
        <div role="status" className="mb-4 text-sm">Loading {selectedDate}… Showing {date} read-only.</div>
      )}
      <div key={date} inert={changingDay} className={styles.grid}>
        <div className={styles.diary}>
          <div role="group" aria-label="Jump to section" className={styles.jumps}>
            <a href="#day-nutrients">Nutrients</a>
            <a href="#day-calories">Calories</a>
            <a href="#day-activities">Activities</a>
          </div>
          <div className={`${styles.tile} ${styles.overview}`}>
            <DayOverview day={shown} />
          </div>
          <div className={styles.mealsHeader}>
            <MealsHeading date={date} meals={meals} />
          </div>
          {/* Meal groups — always render every meal in order, even empty
              ones, so the TUI's meal layout is mirrored and the user can
              drop entries into sections that don't have any yet. */}
          <DiaryMealsBoard date={date} allMeals={allMeals} meals={meals} />
        </div>
        <section
          data-nutrient-tile
          id="day-nutrients"
          className={`${styles.tile} ${styles.nutrients}`}
          aria-label="Daily nutrients"
          tabIndex={0}
        >
          <NutrientSidebar
            summary={nutrientSummary}
            waterMl={waterMl}
            waterTargetMl={waterTargetMl}
            date={date}
            entryCount={meals.reduce((total, meal) => total + meal.entries.length, 0)}
          />
        </section>
        <section id="day-calories" className={`${styles.tile} ${styles.energy}`} tabIndex={-1}>
          <EnergyTile day={shown} />
        </section>
        <section id="day-activities" className={`${styles.tile} ${styles.activities}`} tabIndex={-1}>
          <ActivitiesSection
            editActivity={editActivity}
            date={date}
            initial={activities}
            weightKg={weightOnDate ?? null}
          />
        </section>
      </div>
      {/* Headless RDA-target editor — renders nothing until a sidebar
          row dispatches the open event. Keeps the click-to-edit
          interaction in place instead of routing the user to
          /app/nutrients. */}
      <NutrientTargetEditor nutrients={targetEditorRows} hideTrigger />
      {/* The energy dial and sidebar share the profile target prompt. */}
      <CalorieTargetPrompt />
    </div>
    </Interaction>
  );
}
