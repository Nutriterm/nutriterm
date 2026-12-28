import { startTransition, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { AppNav } from "@/app/app/AppNav";
import { AppAppearance, AppearanceButton } from "@/app/app/appearance/Appearance";
import { APPEARANCE_KEY, defaults, parseAppearance } from "@/app/app/appearance/options";
import { DiaryView } from "@/app/app/diary/DiaryView";
import { MealTimeWriter } from "@/app/app/diary/MealTime";
import { NutrientsView } from "@/app/app/nutrients/NutrientsView";
import { chartNutrients } from "@/app/app/trends/TrendsCharts";
import { TrendsZoomControls } from "@/app/app/trends/TrendsZoomControls";
import { ProfileView } from "@/app/app/profile/ProfileView";
import { localIsoDate } from "@/lib/iso-date";
import { NID } from "@/lib/nutrients";
import { flushEdits, pageReads, pageShows, settled, unsaved } from "@/lib/unsaved";
import styles from "@/app/app/AppShell.module.css";
import Link, { bindRoutes, openFoodLibrary, openSync, shownSearch } from "./router";
import { fillToday, local, readDay, readProfile, historyRows } from "./diary";
import { WindowZoom, ZoomFeedback } from "./zoom";
import { DiaryTools, EditActivity } from "./DiaryTools";
import { DiarySelection } from "./DiarySelection";
import { loadCharts } from "./recharts";
import { BarcodeLookup } from "./BarcodeLookup";
import { Connections } from "./Connections";
import { Icon } from "./Notice";
import { UpdateCheck, UpdatesProvider } from "./UpdateCheck";

declare global {
  interface Window {
    nutritermWeb?: boolean;
    nutritermWebLock?: () => void;
    nutritermSourceUrl?: string;
  }
}

function DiaryMode() {
  const [mode, setMode] = useState("");
  useEffect(() => {
    const show = (event: Event) => setMode((event as CustomEvent<string>).detail);
    window.addEventListener("nutriterm-mode", show);
    window.dispatchEvent(new Event("nutriterm-read-mode"));
    return () => window.removeEventListener("nutriterm-mode", show);
  }, []);
  return mode ? <span className="local-mode" role="status">{mode}</span> : null;
}

function Settings() {
  const web = window.nutritermWeb;
  const modifier = navigator.platform.startsWith("Mac") ? "⌘" : "Ctrl";
  const shortcuts = ["Diary", "Nutrients", "Trends", "Profile", "Settings"];
  return <div className="local-settings">
    <h1 className="text-2xl font-bold" data-page-heading="">Settings</h1>
    <div className="local-preferences">
      <div className="local-settings-stack">
        <section className="local-design">
          <h2>
            <svg width="18" height="18" viewBox="0 0 24 24" stroke="currentColor" strokeWidth="1.7"
              fill="none" strokeLinecap="round" aria-hidden="true">
              <circle cx="12" cy="12" r="9"/><path d="M12 3a9 9 0 0 1 0 18Z" fill="currentColor"/>
            </svg>Appearance
          </h2>
          <p>Customize fonts, spacing and colors.</p>
          <AppearanceButton />
          <WindowZoom />
        </section>
        <section>
          <h2>
            <svg width="18" height="18" viewBox="0 0 24 24" stroke="currentColor" strokeWidth="1.7"
              fill="none" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <ellipse cx="12" cy="5" rx="8.5" ry="3"/><path d="M3.5 5v14a8.5 3 0 0 0 17 0V5M3.5 12a8.5 3 0 0 0 17 0"/>
            </svg>Diary mode <DiaryMode />
          </h2>
          <p>{web ? "Your web host stores this diary." : "This device stores your diary."} Sync with your own server is optional.</p>
          <button className="local-action" type="button" onClick={openSync}>
            <svg width="18" height="18" viewBox="0 0 24 24" stroke="currentColor" strokeWidth="1.7"
              fill="none" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M3 15h18v5H3zM3 15l3-11h12l3 11m-5 2.5h1.5"/>
            </svg>
            {web ? "Sync settings" : "Sync & backups"}
            <span className="local-manage">Manage <Icon d="m9 5 7 7-7 7" size={15} /></span>
          </button>
          {!web && <button className="local-action" type="button" onClick={openFoodLibrary}>
            <svg width="18" height="18" viewBox="0 0 24 24" stroke="currentColor" strokeWidth="1.7"
              fill="none" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M4 4v16M8 4v16M12 6v14M16 4l5 15M4 8h4m-4 8h4"/>
            </svg>
            Food library
            <span aria-hidden="true">→</span>
          </button>}
          {web && <button className="local-action" type="button" onClick={() => window.nutritermWebLock?.()}>Lock diary</button>}
          {web && <p>
            <a href="/LICENSE" target="_blank" rel="noreferrer">AGPLv3</a>{" · "}
            {window.nutritermSourceUrl
              ? <a href={window.nutritermSourceUrl} target="_blank" rel="noreferrer">Download this version’s source</a>
              : "Source included with the local distribution"}
            {" · "}<a href="/RENDERER-LICENSES.txt" target="_blank" rel="noreferrer">Notices</a>
          </p>}
        </section>
        <BarcodeLookup web={web} />
        <Connections web={web} />
        <UpdateCheck web={web} />
      </div>
      <section className="local-keys">
        <h2>
          <svg width="18" height="18" viewBox="0 0 24 24" stroke="currentColor" strokeWidth="1.7"
            fill="none" strokeLinecap="round" aria-hidden="true">
            <rect x="1" y="5" width="22" height="14" rx="3"/><path d="M5 9h.5M10 9h.5M14 9h.5M18 9h.5M5 12h.5M10 12h.5M14 12h.5M18 12h.5M8 15h8"/>
          </svg>Keyboard shortcuts
        </h2>
        <h3>Navigation</h3>
        <dl>
          {shortcuts.map((label, i) => (
            <div key={label}>
              <dt>{label}</dt>
              <dd>{web ? <><kbd>G</kbd> then</> : <kbd>{modifier}</kbd>} <kbd>{i + 1}</kbd></dd>
            </div>
          ))}
          {!web && <div><dt>Open Settings</dt><dd><kbd>{modifier}</kbd> <kbd>,</kbd></dd></div>}
        </dl>
        <h3>Diary</h3>
        <dl>
          <div><dt>Search foods</dt><dd><kbd>/</kbd></dd></div>
          <div><dt>Select rows</dt><dd><kbd>{modifier}</kbd> + click</dd></div>
          <div><dt>Extend selection</dt><dd><kbd>Shift</kbd> + click or ↑ ↓</dd></div>
          <div><dt>Copy, cut, paste</dt><dd><kbd>{modifier}</kbd> <kbd>C</kbd> <kbd>X</kbd> <kbd>V</kbd></dd></div>
          <div><dt>Undo / redo</dt><dd><kbd>{modifier}</kbd> <kbd>Z</kbd> / <kbd>Shift</kbd> <kbd>{modifier}</kbd> <kbd>Z</kbd></dd></div>
        </dl>
        <h3>Window</h3>
        <dl>
          <div><dt>Zoom in or out</dt><dd><kbd>{modifier}</kbd> <kbd>+</kbd> <kbd>−</kbd> or wheel</dd></div>
          <div><dt>Reset zoom</dt><dd><kbd>{modifier}</kbd> <kbd>0</kbd></dd></div>
          <div><dt>Close dialog</dt><dd><kbd>Esc</kbd></dd></div>
        </dl>
      </section>
    </div>
  </div>;
}

async function screen(search: string, opening: boolean) {
  const params = new URLSearchParams(search);
  const tab = params.get("tab") ?? "diary";
  const today = localIsoDate(new Date());
  const date = (tab === "diary" || tab === "nutrients") && params.get("date") || today;
  if (tab === "diary" && date === today) await fillToday(date, opening);
  const { day, settings, tables, references } = await readDay(date);
  const saved = parseAppearance(settings[APPEARANCE_KEY]) ?? defaults;
  switch (tab) {
    case "settings": return { saved, content: <Settings /> };
    case "profile": {
      const [profile] = await Promise.all([readProfile(date, tables, references), loadCharts()]);
      return { saved, content: <ProfileView {...profile} /> };
    }
    case "trends": {
      const range = Number(params.get("range"));
      const count = [7, 30, 90, 180, 365, 730, 1825, 3650].includes(range) ? range : 30;
      const nutrients = chartNutrients();
      const rows = await historyRows(date, count, nutrients);
      // The chart derives each day's saturated fat reference from its own
      // budget. Only an explicit override is fixed across the whole series.
      const sat = tables.nutrient_targets.find(t => String(t.nutrient_id) === NID.SATURATED_FAT);
      const references = Object.fromEntries(day.nutrientSummary
        .filter(({info}) => info.id === NID.FOLATE || info.id === NID.TOTAL_FOLATE || info.id === NID.FOLIC_ACID)
        .map(({info}) => [info.id, {rda: info.rda, ul: info.ul}]));
      if (sat) references[NID.SATURATED_FAT] = sat;
      return { saved, content: <TrendsZoomControls view={date} initialDays={rows} nutrients={nutrients} customDates
        references={references} waterTarget={day.waterTargetMl} /> };
    }
    case "nutrients": {
      const entries = day.meals.flatMap(meal => meal.entries);
      const resolved = new Set(entries.filter(row => row.macros).map(row => row.foodId));
      return { saved, content: <NutrientsView date={date} entryCount={entries.length}
        foodCount={resolved.size} summary={day.nutrientSummary} targetEditorRows={day.targetEditorRows} /> };
    }
    default: return { saved, content:
      <MealTimeWriter.Provider value={setMealTime}>
        <DiaryView initialSnapshot={day} tools={DiaryTools} editActivity={EditActivity} interaction={DiarySelection} />
      </MealTimeWriter.Provider> };
  }
}

function setMealTime(date: string, meal: string, time: string | null, from: { seen?: string | null }) {
  return local("setDailyMealTime", date, meal, time, from);
}

type Page = Awaited<ReturnType<typeof screen>> & { id: number; generation: number; search: boolean };

function App() {
  const [page, setPage] = useState<Page>();
  const [theme, setTheme] = useState(defaults);
  const [failure, setFailure] = useState(false);
  const [opened, setOpened] = useState(false);

  useEffect(() => { if (page) pageShows(page.id); }, [page]);
  // Profile's charts can wait until the first page is painted. If this fails,
  // Profile fetches them itself. Safari has no requestIdleCallback.
  useEffect(() => {
    if (opened) requestAnimationFrame(() =>
      (window.requestIdleCallback ?? setTimeout)(() => void loadCharts().catch(() => {})));
  }, [opened]);
  useEffect(() => {
    if (page?.search && !document.querySelector('[role="dialog"], dialog[open]')) {
      document.querySelector<HTMLButtonElement>("[data-diary-heading] button")?.click();
    }
  }, [page]);

  useEffect(() => {
    let request = 0;
    let generation = 0;
    let loaded = false;
    let search = false;
    let latest = Promise.resolve();
    async function read(navigate: boolean, id: number, unanswered = false): Promise<void> {
      if (navigate) {
        // Suspend interaction with the old day while navigating. Same-day
        // writes only replace the props so open controls and focus survive.
        generation++;
        loaded = false;
        setPage(undefined);
        window.scrollTo(0, 0);
      }
      const opening = !loaded;
      if (opening) setFailure(false);
      const page = () => screen(shownSearch(), opening);
      try {
        const data = await page().catch(async error => {
          // The change is saved, so what's on screen is old. Look once more.
          if (opening || id !== request) throw error;
          await new Promise(resolve => setTimeout(resolve, 500));
          return page();
        });
        if (id !== request) return latest;
        const show = () => {
          setTheme(data.saved);
          setPage({ ...data, id, generation, search });
        };
        // Together with the save that asked for it, so nothing shown early
        // goes back to its old value in between.
        if (opening) show();
        else startTransition(show);
        loaded = true;
        search = false;
        setOpened(true);
        setFailure(false);
      } catch {
        if (id !== request) return latest;
        // A failed read must not unmount unsaved forms. A save that got no
        // answer has already said so.
        if (opening || !unanswered) setFailure(true);
        pageShows(id); // There is nothing newer to wait for.
      }
    }
    // A read that a later one replaces is done when that one is.
    const load = (navigate: boolean, unanswered?: boolean) => {
      pageReads(++request);
      return latest = read(navigate, request, unanswered);
    };
    const detach = bindRoutes(() => void load(true),
      event => load(false, event?.type === "nutriterm-unanswered"), () => { search = true; });
    void load(true);
    return () => {
      request++;
      latest = Promise.resolve();
      detach();
    };
  }, []);

  const shell = styles.shell + " desktop-shell" + (navigator.platform.startsWith("Mac") ? " mac" : "");
  return <AppAppearance className={shell} saved={theme}>
    <ZoomFeedback />
    <UpdatesProvider opened={opened}>
    <header className={styles.rail}>
      <Link href="/app/diary" className={styles.brand}>
        {/* eslint-disable-next-line @next/next/no-img-element -- The desktop bundle has no Next image endpoint. */}
        <img src="./brand.svg" alt="nutriterm" width="364" height="68" className="h-auto w-32 lg:w-36" />
      </Link>
      <AppNav />
      <AppearanceButton compact />
    </header>
    <main className={styles.main} key={page?.generation}>
      {failure && <div role="alert" className="local-error">
        <p>{window.nutritermWeb ? "Couldn’t open your diary. Check your web host connection." : "Couldn’t open your diary. Check your data folder."}</p>
        <button type="button" className="local-action"
          onClick={() => window.dispatchEvent(new Event("diary-refresh"))}>Retry</button>
      </div>}
      {page ? page.content : failure ? null : !opened ? (
        <section role="status" className="local-loading local-welcome">
          <span aria-hidden="true" />
          <h1>Opening your diary</h1>
          <p>Preparing the offline library can take a moment the first time.</p>
        </section>
      ) : <p role="status" className="local-loading">Loading…</p>}
    </main>
    </UpdatesProvider>
  </AppAppearance>;
}

// Native window managers can bypass beforeunload. Ask the shell to defer
// closing only while something is typed or being saved.
if (!window.nutritermWeb && window.__TAURI__) {
  const { core } = window.__TAURI__;
  let armed = false, closing = false, refused = 0;
  const guard = async (pending: boolean) => {
    if (pending === armed) return;
    armed = pending;
    await core.invoke("profile_pending", { pending });
  };
  window.addEventListener("nutriterm-unsaved", event => {
    if (!closing) void guard((event as CustomEvent<boolean>).detail);
  });
  window.addEventListener("input", () => { refused = 0; }, true);
  // Text that can't be saved keeps the window open once. Closing it again,
  // with nothing typed since, closes it. A double click is one attempt.
  window.addEventListener("nutriterm-close-profile", async () => {
    if (closing) return;
    closing = true;
    const again = refused > 0 && performance.now() - refused > 500;
    const saved = await flushEdits().catch(() => false) && await settled();
    if (!saved && !again) {
      refused = performance.now();
      closing = false;
      return void guard(unsaved());
    }
    await guard(false);
    await local("closeAfterProfile");
    closing = unsaved(); // What is given up can't hold the window again.
  });
}

if (!location.search) {
  history.replaceState(null, "", "?tab=diary&date=" + localIsoDate(new Date()));
}
createRoot(document.getElementById("root")!).render(<App />);
