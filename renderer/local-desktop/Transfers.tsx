import { useEffect, useId, useState } from "react";
import { errorMessage } from "@/app/app/diary/action-result";
import { ModalOverlay } from "@/app/app/diary/ModalOverlay";
import { SheetTitle } from "@/app/app/diary/SheetControls";
import { servingCount } from "@/app/app/diary/portions";
import { DateField, isIsoDay } from "@/app/app/DateField";
import { usePhone } from "@/app/app/usePhone";
import { localIsoDate } from "@/lib/iso-date";
import { local } from "./diary";
import { contents, setClipboard, useClipboard, type Clipboard, type Selection } from "./clipboard";
import styles from "./Transfers.module.css";

type Entry = { id: string; name: string; grams: number; servings?: number | null };
type Meal = { name: string; time: string | null; items: Entry[] };
type Activity = { id: string; name: string; kcal: number; included: boolean };
type Day = { date: string; revision: string; meals: Meal[]; activities: Activity[] };
type Props = { date: string; onClose: () => void; onChanged: () => void };

const empty: Selection = { meals: [], entries: [], activities: [] };
const count = (s: Selection) => s.meals.length + s.entries.length + s.activities.length;
const toggle = (ids: string[], id: string) => ids.includes(id) ? ids.filter(i => i !== id) : [...ids, id];

function useDay(date: string) {
  const [value, set] = useState<{ date: string; day?: Day; error?: string }>();
  useEffect(() => {
    if (!isIsoDay(date)) return;
    let current = true;
    local<Day>("transferDay", date).then(day => {
      if (current) set({ date, day });
    }, error => {
      if (current) set({ date, error: errorMessage(error) });
    });
    return () => { current = false; };
  }, [date]);
  return value?.date === date ? value : undefined;
}

export function Transfers({ date, onClose, onChanged }: Props) {
  const title = useId();
  const clip = useClipboard();
  const [from, setFrom] = useState(clip?.source.date ?? date);
  const [to, setTo] = useState(date);
  const [slot, setSlot] = useState("");
  const [picked, setPicked] = useState<Selection>(empty);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [undo, setUndo] = useState<string | null>(null);
  const [redo, setRedo] = useState<string | null>(null);
  const phone = usePhone();
  const source = useDay(from);
  const dest = useDay(to);
  const today = localIsoDate(new Date());
  const day = source?.day;
  const selected = !!day && count(picked) > 0;
  const same = clip && clip.source.date === to;
  const canPaste = !!clip && !!dest?.day && !(clip.cut && same && !slot);
  const wholeDay = !!day?.meals.length && day.meals.every(m => picked.meals.includes(m.name));
  const allActivities = !!day?.activities.length && day.activities.every(a => picked.activities.includes(a.id));

  useEffect(() => {
    let current = true;
    local<{label: string | null; redoLabel: string | null}>("transferUndoStatus").then(status => {
      if (current) { setUndo(status.label); setRedo(status.redoLabel); }
    }, () => {});
    return () => { current = false; };
  }, []);

  function change(s: Selection) {
    setPicked(s);
    stage(null);
  }
  function group(meal: Meal) {
    const keys = meal.items.map(entry => entry.id);
    const entries = picked.entries.filter(id => !keys.includes(id));
    if (!picked.meals.includes(meal.name)) entries.push(...keys);
    change({ ...picked, meals: toggle(picked.meals, meal.name), entries });
  }
  function selectEntry(meal: Meal, entry: Entry) {
    // Individual food selection deliberately excludes the meal heading,
    // even when the user selects every entry one by one.
    change({ ...picked, entries: toggle(picked.entries, entry.id),
      meals: picked.meals.filter(m => m !== meal.name) });
  }
  function collect(cut: boolean) {
    if (!day || !selected) return null;
    return { ...picked, source: { date: from, revision: day.revision }, cut };
  }
  function stage(value: Clipboard | null) {
    setClipboard(value);
    setError("");
  }
  async function apply(value: Clipboard | null, duplicate = false) {
    if (pending || !value) return;
    setPending(true);
    setError("");
    try {
      await local("transferApply", {
        ...value, to: duplicate ? from : to, slot: duplicate ? null : slot || null,
      });
      if (!duplicate && (value.cut || same)) stage(null);
      onChanged();
      onClose();
    } catch (e) { setError(errorMessage(e)); setPending(false); }
  }
  async function revert(direction: "Undo" | "Redo") {
    setPending(true);
    try {
      await local("transfer" + direction);
      stage(null);
      onChanged();
      onClose();
    } catch (e) { setError(errorMessage(e)); setPending(false); }
  }
  function destination(value: string) {
    setTo(value);
    setSlot("");
    setError("");
  }

  const history = <>
    {undo && <button type="button" disabled={pending} onClick={() => revert("Undo")}>↶ Undo {undo}</button>}
    {redo && <button type="button" disabled={pending} onClick={() => revert("Redo")}>↷ Redo {redo}</button>}
  </>;
  const paste = <>
    {(error || dest?.error) && <p role="alert" className={styles.error}>{error || dest?.error}</p>}
    <button type="button" className={styles.paste} data-sheet-action="main" disabled={!canPaste}
      onClick={() => apply(clip)}>{pending ? "Saving…" : "Paste"}</button>
  </>;

  return <ModalOverlay labelledBy={title} className={styles.modal} bare onClose={pending ? undefined : onClose}>
    {phone ? <SheetTitle id={title} icon="swap">Move or Copy</SheetTitle> : <header className={styles.header}>
      <h2 id={title}>Move or copy</h2>
      {history}
      <button type="button" disabled={pending} onClick={onClose} aria-label="Close transfers">✕</button>
    </header>}
    <div data-sheet-body=""><fieldset className={styles.body} disabled={pending}>
      {phone && (undo || redo) && <div className={styles.history}>{history}</div>}
      <div className={styles.source}>
        <div className={styles.line}>
          <DateField inline label="From" calendar="source" value={from} onChange={value => {
            setFrom(value);
            change(empty);
          }} />
          <button type="button" onClick={() => { setFrom(today); change(empty); }}>Today</button>
        </div>
        <div className={styles.filters}>
          <label><input type="checkbox" checked={wholeDay} disabled={!day?.meals.length}
            onChange={() => day && change({ ...picked,
              meals: wholeDay ? [] : day.meals.map(m => m.name),
              entries: wholeDay ? [] : day.meals.flatMap(m => m.items.map(e => e.id)),
            })} />All meals</label>
          <label><input type="checkbox" checked={allActivities} disabled={!day?.activities.length}
            onChange={() => day && change({ ...picked,
              activities: allActivities ? [] : day.activities.map(a => a.id),
            })} />Activities</label>
        </div>
        <div className={styles.list}>
          {!day && <p>{source?.error || (isIsoDay(from) ? "Loading…" : "Choose a valid date (YYYY-MM-DD)")}</p>}
          {day?.meals.map(meal => <section key={meal.name}>
            <label className={styles.heading}>
              <input type="checkbox" checked={picked.meals.includes(meal.name)}
                ref={el => { if (el) el.indeterminate = !picked.meals.includes(meal.name)
                  && meal.items.some(e => picked.entries.includes(e.id)); }}
                onChange={() => group(meal)} />
              <span>{meal.name}</span><small>{meal.time || (meal.items.length ? "" : "Empty")}</small>
            </label>
            {meal.items.map(item => <label key={item.id} className={styles.item}>
              <input type="checkbox" checked={picked.entries.includes(item.id)} onChange={() => selectEntry(meal, item)} />
              <span>{item.name}</span><small>
                {item.servings != null ? servingCount(item.servings) : Number(item.grams.toFixed(2)) + " g"}</small>
            </label>)}
          </section>)}
          {!!day?.activities.length && <section>
            <div className={styles.heading}>Activities</div>
            {day.activities.map(a => <label key={a.id} className={styles.item}>
              <input type="checkbox" checked={picked.activities.includes(a.id)}
                onChange={() => change({ ...picked, activities: toggle(picked.activities, a.id) })} />
              <span>{a.name}{!a.included && " (excluded)"}</span><small>{a.kcal} kcal</small>
            </label>)}
          </section>}
        </div>
        <div className={styles.actions}>
          <button type="button" disabled={!selected} onClick={() => stage(collect(false))}>Copy</button>
          <button type="button" disabled={!selected} onClick={() => stage(collect(true))}>Cut</button>
          <button type="button" disabled={!selected} title="Make a second copy on the source day"
            onClick={() => apply(collect(false), true)}>Duplicate</button>
        </div>
      </div>
      <div className={styles.target}>
        <div className={styles.line}>
          <DateField inline label="To" calendar="destination" value={to} onChange={destination} />
          <button type="button" onClick={() => destination(today)}>Today</button>
        </div>
        {!isIsoDay(to) && <p role="status" className={styles.error}>Choose a valid date (YYYY-MM-DD)</p>}
        <label className={styles.select}>Destination
          <select value={slot} onChange={event => setSlot(event.target.value)}>
            <option value="">Keep meal names</option>
            {dest?.day?.meals.map(m => <option key={m.name} value={m.name}>{m.name}</option>)}
          </select>
        </label>
        <div className={styles.clip} aria-live="polite">
          {clip ? <>
            <strong>{clip.cut ? "Cut" : "Copied"} · {clip.source.date}</strong>
            <p>{contents(clip)}</p>
            <button type="button" onClick={() => change(empty)}>Clear selection</button>
          </> : <p>Select meals, foods or activities, then choose Copy or Cut. Duplicate makes a second copy on the original day.</p>}
        </div>
        {clip && <p className={styles.hint}>
          {clip.cut && "Cut items stay in place until you paste. "}
          {same && clip.cut ? "Choose another date or move foods to another meal." :
            slot ? "Only foods and activities transfer. Meal headings and times stay in place." :
            "Existing entries and meal times are kept."}
        </p>}
        {!phone && paste}
      </div>
    </fieldset></div>
    {phone && <div data-sheet-foot="" className={styles.foot}>{paste}</div>}
  </ModalOverlay>;
}
