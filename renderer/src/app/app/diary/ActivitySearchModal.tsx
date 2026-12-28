"use client";

import { useEffect, useId, useRef, useState, useTransition } from "react";
import { useRouter } from "next/navigation";
import {
  ACTIVITY_CATEGORIES,
  type CatalogActivity,
  DEFAULT_WEIGHT_KG,
  categoryLabel,
  kcalFromMet,
  usedDefaultWeight,
} from "@/lib/activities";
import { readNumber } from "@/lib/numbers";
import { DialogButton, DialogEmpty, DialogList, DialogPanel, DialogSearch, DialogView } from "../DialogFrame";
import frame from "../DialogFrame.module.css";
import { Segment } from "../profile/ProfileFields";
import {
  addActivityFromCatalog,
  getRecentCatalogActivities,
  searchActivityCatalog,
} from "./activity-catalog-actions";
import { ActivityError, ActivityForm, activityHeading, ActivityNumber, ActivityPicture } from "./ActivityFields";
import { alertIfFailed } from "./action-result";
import { CustomActivity, type ActivityDraft, type OptimisticActivity } from "./CustomActivity";
import { DiaryIcon } from "./DiaryIcon";
import styles from "./ActivityFields.module.css";

interface Props {
  date: string;
  /** User's current weight in kg, used for the live kcal preview.
   *  Falls back to {@link DEFAULT_WEIGHT_KG} when missing. */
  weightKg: number | null;
  onClose: () => void;
  /** Optional optimistic-add hook. Lets the surrounding
   *  ActivitiesSection insert the row instantly before the server
   *  action lands. */
  onOptimisticAdd?: (row: OptimisticActivity) => void;
  /** What was typed for an activity of the user's own, kept while the
   *  dialog is closed. */
  draft: ActivityDraft;
  onDraft: (draft: ActivityDraft) => void;
  /** Opens on the custom activity, without the list behind it. */
  custom?: boolean;
}

type Filter = { query: string; category: string; browsing: boolean };

/** The user's recent activities and the whole catalog, a few hundred short
 *  rows, so typing only filters them. */
function useActivities(wanted: boolean) {
  const [recent, setRecent] = useState<CatalogActivity[]>();
  const [catalog, setCatalog] = useState<CatalogActivity[] | "failed">();
  const [attempt, setAttempt] = useState(1);

  useEffect(() => {
    if (!wanted) return;
    let cancelled = false;
    getRecentCatalogActivities().then((rows) => {
      if (!cancelled) setRecent(rows);
    }, () => {
      if (cancelled) return;
      setRecent([]);
      alertIfFailed({ error: "Couldn’t load recent activities." });
    });
    return () => {
      cancelled = true;
    };
  }, [wanted]);

  useEffect(() => {
    if (!wanted) return;
    let cancelled = false;
    searchActivityCatalog({ limit: 1000 }).then((rows) => {
      if (!cancelled) setCatalog(rows);
    }, () => {
      if (!cancelled) setCatalog("failed");
    });
    return () => {
      cancelled = true;
    };
  }, [wanted, attempt]);

  return {
    recent, catalog,
    retry() {
      setCatalog(undefined);
      setAttempt(attempt + 1);
    },
  };
}

/** Search → pick an activity → enter its duration → save, or an activity of
 *  the user's own. */
export function ActivitySearchModal(props: Props) {
  const { draft, onDraft, onClose, custom = false } = props;
  const activities = useActivities(!custom);
  const [view, setView] = useState<CatalogActivity | "list" | "custom">(custom ? "custom" : "list");
  const [filter, setFilter] = useState<Filter>({ query: "", category: "", browsing: false });
  const [duration, setDuration] = useState("30");
  const back = () => setView("list");
  // What was searched for is the new activity's name, unless it already was.
  const carried = useRef("");
  function ownActivity(name: string) {
    if (name && name !== carried.current) onDraft({ name, kcal: name === draft.name ? draft.kcal : "" });
    carried.current = name;
    setView("custom");
  }

  return (
    <DialogPanel size={view === "list" ? "medium" : "narrow"} onClose={onClose}>
      {view === "custom" ? <CustomActivity {...props} onBack={custom ? undefined : back} />
        : view === "list" ? <ActivityList {...activities} filter={filter} onFilter={setFilter}
          onPick={setView} onOwn={ownActivity} onClose={onClose} />
        : <ActivityDetails {...props} activity={view} duration={duration} onDuration={setDuration} onBack={back} />}
    </DialogPanel>
  );
}

function ActivityList({ recent, catalog, retry, filter, onFilter, onPick, onOwn, onClose }: ReturnType<typeof useActivities> & {
  filter: Filter;
  onFilter: (filter: Filter) => void;
  onPick: (activity: CatalogActivity) => void;
  onOwn: (name: string) => void;
  onClose: () => void;
}) {
  const search = useRef<HTMLInputElement>(null);
  const { query, category, browsing } = filter;
  const name = query.trim();
  const words = name.toLowerCase().split(/\s+/);
  const start = !name && !category && !browsing;
  const showRecent = start && !!recent?.length;
  const loadingRecent = start && !recent;
  const failed = catalog === "failed" && !showRecent && !loadingRecent;
  const shown = showRecent ? recent : loadingRecent || catalog === "failed" ? undefined : catalog?.filter((a) =>
    (!category || a.category === category) && words.every((word) => a.name.toLowerCase().includes(word)));
  const own = () => onOwn(name);

  return (
    <DialogView title="Add Activity" icon={activityHeading} onClose={onClose} footer={<>
      <DialogButton look="link" icon="plus" onClick={own}>Custom activity</DialogButton>
      {showRecent
        ? <DialogButton icon="list" onClick={() => onFilter({ ...filter, browsing: true })}>Browse all</DialogButton>
        : <DialogButton onClick={onClose}>Cancel</DialogButton>}
    </>}>
      <div className={frame.tools}>
        <DialogSearch field={search} value={query} onValue={(query) => onFilter({ ...filter, query })} autoFocus
          placeholder="Search activities" aria-label="Search activities"
          onKeyDown={(event) => {
            if (event.key !== "Enter" || event.repeat || event.nativeEvent.isComposing || !shown) return;
            event.preventDefault(); // Or the same key would send the next form.
            if (shown.length) onPick(shown[0]);
            else own();
          }} />
        <select aria-label="Activity category" value={category}
          onChange={(event) => onFilter({ ...filter, category: event.target.value })}>
          <option value="">All categories</option>
          {ACTIVITY_CATEGORIES.map((c) => <option key={c} value={c}>{categoryLabel(c)}</option>)}
        </select>
      </div>
      {shown?.length ? <>
        <div className={`${frame.labels} ${styles.row}`}>
          <span role="status">
            {showRecent ? "Recent activities" : `${shown.length} ${shown.length === 1 ? "activity" : "activities"}`}
          </span>
          <span>Intensity</span>
          <span title="Metabolic equivalent of task">MET</span>
        </div>
        <DialogList about={[name, category, browsing].join()} data-testid="activity-results">
          {shown.map((a) => (
            <button key={a.id} type="button" className={`${styles.row} ${styles.activity}`} onClick={() => onPick(a)}>
              <span><ActivityPicture name={a.name} />{a.name}</span>
              <small data-intensity={a.intensity}>{a.intensity}</small>
              <b><span className="sr-only">MET </span>{a.met}</b>
              <DiaryIcon name="right" size={15} />
            </button>
          ))}
        </DialogList>
      </> : shown ? (
        <DialogEmpty title={name ? `No matches for “${name}”` : "No matching activities"}>
          {category && <DialogButton onClick={() => onFilter({ ...filter, category: "" })}>Search all categories</DialogButton>}
          <DialogButton look="primary" icon="plus" onClick={own}>Add custom activity</DialogButton>
        </DialogEmpty>
      ) : failed ? (
        <DialogEmpty title="Couldn’t load activities">
          <DialogButton onClick={retry}>Try again</DialogButton>
        </DialogEmpty>
      ) : (
        <p role="status" className={styles.loading}>
          {loadingRecent ? "Loading recent activities…" : "Loading activities…"}
        </p>
      )}
    </DialogView>
  );
}

/**
 * The kcal preview updates live from MET × weight × hours so the
 * user knows what they're committing to before tapping Save. The
 * server recomputes the same number on insert (using the
 * server-side weight lookup), so the preview can't be tampered with.
 */
function ActivityDetails({ date, weightKg, onClose, onOptimisticAdd, activity, duration, onDuration, onBack }: Props & {
  activity: CatalogActivity;
  duration: string;
  onDuration: (minutes: string) => void;
  onBack: () => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const [pending, startTransition] = useTransition();
  const router = useRouter();
  const form = useId();
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => {
    // On a phone the keyboard would cover the buttons for the usual lengths.
    if (window.matchMedia?.("(pointer: coarse)").matches) return;
    field.current?.focus();
    field.current?.select();
  }, []);

  const minutes = Math.trunc(readNumber(duration));
  const valid = minutes >= 1 && minutes <= 1440;
  const kcal = valid ? kcalFromMet(activity.met, weightKg, minutes) : 0;
  const usualWeight = usedDefaultWeight(weightKg);

  function handleSubmit() {
    if (!valid || pending) return;
    setError(null);
    startTransition(async () => {
      if (onOptimisticAdd) {
        onOptimisticAdd({
          id: `optimistic-${Date.now()}`,
          date,
          name: activity.name,
          kcal,
          included: true,
          activity_catalog_id: activity.id,
          duration_minutes: minutes,
        });
      }
      const res = await addActivityFromCatalog({
        date,
        catalogId: activity.id,
        durationMinutes: minutes,
      });
      if (!res.ok) {
        setError(res.error ?? "Couldn’t save the activity. Your edits are still here.");
        return;
      }
      router.refresh();
      onClose();
    });
  }

  return (
    <DialogView title={activity.name} icon={<span className={styles.heading}><DiaryIcon name="timer" size={20} /></span>}
      onClose={onClose} footer={<>
        <DialogButton look="quiet" icon="back" disabled={pending} onClick={onBack}>Back</DialogButton>
        <DialogButton look="primary" icon="check" type="submit" form={form} disabled={pending || !valid}>
          {pending ? "Saving…" : "Add to diary"}
        </DialogButton>
      </>}>
      <ActivityForm id={form} noValidate onSubmit={(event) => {
        event.preventDefault();
        handleSubmit();
      }}>
        <div className={styles.about}>
          <ActivityPicture name={activity.name} />
          {categoryLabel(activity.category)} · {activity.met} MET · {activity.intensity}
        </div>
        <ActivityNumber ref={field} label="Duration" unit="min" aria-label="Duration (minutes)" min={1} max={1440}
          value={duration} onChange={(event) => onDuration(event.target.value)} disabled={pending} />
        <Segment label="Usual durations" value={readNumber(duration)} onChange={(n) => onDuration(String(n))}
          options={[15, 30, 45, 60].map((n) => [n, `${n} min`] as const)} />
        <div className={styles.burn}>
          <span>
            Estimated burn
            <small>{activity.met} MET · {usualWeight ? `${DEFAULT_WEIGHT_KG} kg (default)` : `${weightKg} kg`}</small>
          </span>
          <strong data-testid="kcal-preview">{valid ? `${kcal} kcal` : "—"}</strong>
        </div>
        {usualWeight && <p role="note">Log your weight in the diary for a more personal estimate.</p>}
        <ActivityError>{error}</ActivityError>
      </ActivityForm>
    </DialogView>
  );
}
