"use client";

import { useEffect, useId, useRef, useState } from "react";
import { formatPrimary } from "@/app/app/CalendarPicker";
import { usePhone } from "@/app/app/usePhone";
import { changedElsewhere, errorMessage } from "@/app/app/diary/action-result";
import { DiaryIcon } from "@/app/app/diary/DiaryIcon";
import { ModalOverlay } from "@/app/app/diary/ModalOverlay";
import { SheetTitle } from "@/app/app/diary/SheetControls";
import { NameInput } from "@/app/app/diary/limits";
import { servingCount } from "@/app/app/diary/portions";
import { NumberInput } from "@/app/app/NumberInput";
import { LIMITS, readNumber } from "@/lib/numbers";
import { useWhenRead } from "@/lib/unsaved";
import { local, setDefaultTemplate } from "./diary";
import s from "./Kitchen.module.css";

type Props = { date: string; revision?: string; onClose: () => void; onChanged: () => void };
type Food = { id: number; description: string; brand: string | null; recipe: boolean };
type Hit = Pick<Food, "id" | "description"> & { brand?: string | null; kcal: number | null; retired?: boolean; per_serving?: boolean };
type Item = Food & {
  per_serving?: boolean;
  gtin?: string | null;
  unit: string; grams: number; servings?: number | null; yield_grams?: number | null;
  nutrients: Record<string, number>; ingredients: (Hit & { grams: number })[];
};
type Meal = { name: string; count: number };
type Template = { id: number; name: string; kind?: "meal" | "day"; isDefault: boolean; items: { meal: string; description: string; grams: number; servings?: number | null }[] };
type Library = { foods: Food[]; templates: Template[]; meals: Meal[] };
type View = { mode: "foods" | "templates" | "save" } | { mode: "form"; recipe: boolean; item?: Item }
  | { mode: "detail"; item: Item } | { mode: "apply"; template: Template };
type Run = (fn: () => Promise<void>) => void;
const fields = [
  ["1008", "Energy", "kcal"], ["1003", "Protein", "g"], ["1005", "Carbs", "g"],
  ["1004", "Fat", "g"], ["1079", "Fiber", "g"], ["2000", "Sugar", "g"], ["1093", "Sodium", "mg"],
];
const typed = (text: string) => readNumber(text) || 0;
const units = (n: number) => Number(n.toPrecision(5));
const calories = (n: number | null) => n == null ? "Energy unknown" : Math.round(n) + " kcal";
const options = (meals: Meal[]) => meals.map(m => <option key={m.name}>{m.name}</option>);

function Ingredients({ rows, change, exclude }: {
  rows: (Hit & { grams: string })[]; change: (rows: (Hit & { grams: string })[]) => void; exclude?: number;
}) {
  const [query, setQuery] = useState("");
  const [matches, setMatches] = useState<{ query: string; hits: Hit[]; failed?: boolean }>();
  const term = query.trim();
  const last = useRef<Promise<void>>(Promise.resolve());
  useEffect(() => {
    if (!term) return;
    let active = true;
    // One at a time. Text that has changed again by its turn is skipped.
    last.current = last.current.then(() => active ? local<Hit[]>("search", term, 16).then(hits => {
      // Ingredients are weighed.
      if (active) setMatches({ query: term, hits: hits.filter(h => h.id !== exclude && !h.per_serving) });
    }, () => { if (active) setMatches({ query: term, hits: [], failed: true }); }) : undefined);
    return () => { active = false; };
  }, [term, exclude]);
  const hits = matches?.query === term ? matches.hits : [];
  function add(hit: Hit) {
    if (rows.some(r => r.id === hit.id)) return;
    change([...rows, { ...hit, grams: "100" }]);
    setQuery("");
  }
  return <>
    <label>Ingredients
      <input type="search" placeholder="Search the food library" value={query} onChange={e => setQuery(e.target.value)}
        onKeyDown={e => {
          if (e.key === "Enter") { e.preventDefault(); if (hits[0]) add(hits[0]); }
          if (e.key === "Escape" && query) { e.preventDefault(); setQuery(""); }
        }} />
    </label>
    {term && <div className={s.results}>
      {hits.map(h => {
        const selected = rows.some(row => row.id === h.id);
        return <button key={h.id} type="button" disabled={selected} className={s.line} onClick={() => add(h)}>
          <span>{h.description}{h.brand && <small>{h.brand}</small>}</span>
          <small>{selected ? "Added" : h.kcal === null ? "Add" : calories(h.kcal) + " / 100 g"}</small>
        </button>;
      })}
      {!hits.length && <p role="status">{matches?.query !== term ? "Searching…" : matches.failed ? "Search unavailable" : "No matching foods"}</p>}
    </div>}
    {rows.map((row, i) => <div key={row.id} className={s.line}>
      <span>{row.description}{row.retired && <small>Original food · retired</small>}</span>
      <NumberInput aria-label={row.description + " grams"} min={LIMITS.grams[0]} max={LIMITS.grams[1]} required step="any" value={row.grams}
        onChange={e => change(rows.map((r, j) => i === j ? { ...r, grams: e.target.value } : r))} />g
      <button type="button" aria-label={"Remove " + row.description} onClick={() => change(rows.filter((_, j) => i !== j))}>×</button>
    </div>)}
  </>;
}

function sameIngredients(rows: { id: number; grams: string }[], original: Item["ingredients"]) {
  if (rows.length !== original.length) return false;
  // Compare a multiset, since a legacy recipe can repeat an ingredient.
  const order = (items: { id: number; grams: number }[]) =>
    [...items].sort((a, b) => a.id - b.id || a.grams - b.grams);
  const saved = order(original);
  return order(rows.map(row => ({ id: row.id, grams: typed(row.grams) })))
    .every((row, i) => row.id === saved[i].id && row.grams === saved[i].grams);
}

function FoodForm({ recipe, item, save }: {
  recipe: boolean; item?: Item; save: (value: object) => void;
}) {
  const [rows, setRows] = useState(() => (item?.ingredients ?? []).map(r => ({ ...r, grams: String(r.grams) })));
  const finished = item?.yield_grams;
  // A weighed batch still has a known serving count even though its weight
  // stays fixed. Retain that count if the user switches to calculated weight.
  const [count, setCount] = useState(() => String(item?.servings ??
    (item && finished && item.grams > 0 ? finished / item.grams : 1)));
  const [auto, setAuto] = useState(recipe && (!item || !!item.servings));
  const [weight, setWeight] = useState(item ? String(item.grams) : recipe ? "" : "100");
  const [error, setError] = useState("");
  const total = rows.reduce((n, i) => n + typed(i.grams), 0);
  const kcal = rows.some(i => i.kcal == null) ? null : rows.reduce((n, i) => n + typed(i.grams) * Number(i.kcal) / 100, 0);
  const portion = !auto ? typed(weight) : typed(count) > 0 ? total / typed(count) : 0;
  const unchanged = !auto && item && sameIngredients(rows, item.ingredients);
  // Older recipes may lack a yield or a complete ingredient nutrient list.
  // A rename or portion change retains the saved nutrition per 100 g.
  const batch = auto ? total : finished ?? total;
  const stored = item?.nutrients["1008"];
  const servingKcal = !auto && unchanged
    ? (stored == null ? null : stored * portion / 100)
    : (kcal === null || !batch ? null : kcal * portion / batch);
  return <form onSubmit={event => {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    const nutrients = { ...item?.nutrients };
    for (const [id] of fields) {
      const val = data.get(id);
      if (val) nutrients[id] = readNumber(String(val));
      else delete nutrients[id];
    }
    if (!recipe && !Object.keys(nutrients).length) return setError("Add at least one nutrient amount.");
    if (recipe && !rows.length) return setError("Add an ingredient first.");
    save({ ...(item && { id: item.id }), recipe, description: data.get("description"), brand: data.get("brand"),
      ...(!recipe && {gtin: data.get("gtin")}),
      unit: data.get("unit"), grams: auto ? null : readNumber(weight), nutrients, servings: auto ? readNumber(count) : 1,
      ingredients: rows.map(r => ({ id: r.id, grams: readNumber(r.grams) })) });
  }}>
    <div className={s.grid}>
      <label>{recipe ? "Recipe name" : "Food name"}
        <NameInput label={recipe ? "Recipe name" : "Food name"} name="description" required autoFocus defaultValue={item?.description} />
      </label>
      {recipe ? <label>Servings<NumberInput step="any" required min={LIMITS.recipeServings[0]} max={LIMITS.recipeServings[1]} value={count}
        disabled={!auto} onChange={e => setCount(e.target.value)} /></label> :
        <label>Brand<NameInput label="Brand" name="brand" placeholder="Optional" defaultValue={item?.brand ?? ""} /></label>}
    </div>
    {!recipe && <label>Barcode (optional)<input type="text" inputMode="numeric" maxLength={48} name="gtin"
      placeholder="UPC, EAN or GTIN" defaultValue={item?.gtin ?? ""} /></label>}
    {recipe && <Ingredients rows={rows} change={setRows} exclude={item?.id} />}
    {recipe && <label className={s.calculate}>
      <input type="checkbox" checked={auto} onChange={event => {
        if (!event.target.checked && !weight && portion > 0) setWeight(String(portion));
        setAuto(event.target.checked);
      }} />
      Calculate from ingredients
    </label>}
    {recipe && rows.length > 0 && <p className={s.total} aria-live="polite">
      {units(total)} g ingredients · {finished != null && !auto && <>{units(finished)} g finished · </>}
      {units(portion)} g per serving · {calories(servingKcal)} per serving
    </p>}
    <div className={s.grid}>
      <label>Serving name<NameInput label="Serving name" name="unit" required defaultValue={item?.unit ?? "serving"} /></label>
      {!item?.per_serving && <label>Grams per serving<NumberInput step="any" required={!auto} disabled={auto} min={LIMITS.grams[0]} max={LIMITS.grams[1]} value={auto ? "" : weight}
        onChange={e => {
          setWeight(e.target.value);
          if (finished && typed(e.target.value) > 0) setCount(String(finished / typed(e.target.value)));
        }} placeholder={"Auto · " + units(portion) + " g"} /></label>}
    </div>
    {recipe && auto && <p>
      Each serving weighs the total ingredient weight divided by the number of servings.
      {finished != null && ` Saving will replace the recorded ${units(finished)} g finished weight.`}
    </p>}
    {recipe && !auto && <p>
      {finished != null
        ? "The finished weight and serving weight stay fixed when ingredients change."
        : "The serving weight stays fixed when ingredients change."}
      {finished == null && item && !unchanged && " No finished weight was recorded. Nutrition now uses the total ingredient weight."}
    </p>}
    {!recipe &&
      <>
        <p>Amounts per {item?.per_serving ? "serving" : "100 g"}. Leave unknown values blank.</p>
        <div className={s.values}>{fields.map(([id, label, unit]) => <label key={id}>{label} ({unit})
          <NumberInput name={id} step="any" min="0" max={LIMITS.foodNutrient[1]} placeholder="—" defaultValue={item?.nutrients[id]} />
        </label>)}</div>
      </>}
    {item && <p>Previously logged foods, recipes and templates keep their original nutrition.</p>}
    {error && <p role="alert">{error}</p>}
    <button className={s.primary} type="submit">{recipe ? "Save recipe" : "Save food"}</button>
  </form>;
}

function LogFood({ item, meals, date, log, edit, retire }: {
  item: Item; meals: Meal[]; date: string; log: (value: object) => void; edit: () => void; retire: () => void;
}) {
  const [quantity, setQuantity] = useState("1");
  const [confirm, setConfirm] = useState(false);
  const count = typed(quantity);
  const grams = count * item.grams;
  return <form onSubmit={e => {
    e.preventDefault();
    log({ date, meal: new FormData(e.currentTarget).get("meal"), food_id: item.id, serving_qty: count,
      serving_unit: item.unit, gram_weight: grams });
  }}>
    <h3>{item.description}</h3>
    {item.recipe && item.yield_grams != null && <p>Finished weight · {units(item.yield_grams)} g</p>}
    {item.brand && <p>{item.brand}</p>}
    {item.gtin && <p>GTIN {item.gtin}</p>}
    {item.ingredients.map(r => <div className={s.line} key={r.id}><span>{r.description}</span><small>{units(r.grams)} g</small></div>)}
    <div className={s.grid}>
      <label>Meal<select name="meal" required>{options(meals)}</select></label>
      <label>Servings · {item.unit}<NumberInput step="any" required min="0.000001" value={quantity} onChange={e => setQuantity(e.target.value)} /></label>
    </div>
    <div className={s.total}>{!item.per_serving && units(grams) + " g · "}{calories(item.nutrients["1008"] == null ? null : item.nutrients["1008"] * grams / 100)}</div>
    {confirm ? <>
      <p>Remove from food search? Existing entries and recipes will keep their nutrition.</p>
      <div className={s.actions}>
        <button type="button" onClick={() => setConfirm(false)}>Cancel</button>
        <button className={s.danger} type="button" onClick={retire}>Remove from library</button>
      </div>
    </> : <div className={s.actions}>
      <button type="button" onClick={edit}>Edit</button>
      <button type="button" onClick={() => setConfirm(true)}>Retire</button>
      <button className={s.primary} type="submit">Add to diary</button>
    </div>}
  </form>;
}

function isDay(template: Template) {
  return template.kind ? template.kind === "day"
    : template.isDefault || new Set(template.items.map(i => i.meal)).size > 1;
}

function TemplateDetail({ template, date, revision, meals, apply, remove, toggle }: {
  template: Template; date: string; revision?: string; meals: Meal[];
  apply: (meal: string | null, replace: boolean, seen?: string) => void;
  remove: () => void; toggle: () => void;
}) {
  const distinct = [...new Set(template.items.map(i => i.meal))];
  const wholeDay = isDay(template);
  const [target, setTarget] = useState("");
  const [confirm, setConfirm] = useState<"delete" | "replace" | null>(null);
  // The day as it was when the question came up.
  const [seen, setSeen] = useState(revision);
  const replace = useWhenRead(() => {
    setSeen(revision);
    setConfirm("replace");
  });
  return <>
    <h3>{template.name}</h3>
    {template.items.map((item, i) => <div className={s.line} key={i}>
      <span><small>{item.meal}</small>{item.description}</span><small>
        {item.servings != null ? servingCount(item.servings) : units(item.grams) + " g"}</small>
    </div>)}
    {!wholeDay && distinct.length === 1 && <label>Destination meal
      <select value={target} onChange={e => setTarget(e.target.value)}>
        <option value="">{distinct[0]} · original</option>
        {options(meals.filter(m => m.name !== distinct[0]))}
      </select>
    </label>}
    {confirm ? <>
      <p>{confirm === "delete" ? "Delete this template? Logged foods will stay in the diary." :
        "Replace all foods on " + date + "? Activities and journal entries will stay in place."}</p>
      <div className={s.actions}>
        <button onClick={() => setConfirm(null)}>Cancel</button>
        <button className={s.danger} onClick={confirm === "delete" ? remove : () => {
          setConfirm(null);
          apply(null, true, seen);
        }}>
          {confirm === "delete" ? "Delete template" : "Replace all foods"}
        </button>
      </div>
    </> : <>
      <p>The default fills today’s diary once if it has never contained foods. It uses the original meals.</p>
      <div className={s.actions}>
        <button onClick={toggle} disabled={!template.isDefault && !template.items.length}>
          {template.isDefault ? "Clear default" : "Set as default"}
        </button>
        <button onClick={() => setConfirm("delete")}>Delete</button>
        {wholeDay && template.items.length > 0 && <button onClick={() => replace()}>Replace day</button>}
        <button className={s.primary} disabled={!template.items.length} onClick={() => apply(target || null, false)}>Add to diary</button>
      </div>
    </>}
  </>;
}

export function Kitchen({ date, revision, onClose, onChanged }: Props) {
  const label = useId();
  const [library, setLibrary] = useState<Library>();
  const [view, setView] = useState<View>({ mode: "foods" });
  const [query, setQuery] = useState("");
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  const [limit, setLimit] = useState(30);
  const [status, setStatus] = useState("");
  const phone = usePhone();
  useEffect(() => {
    let live = true;
    local<Library>("kitchenIndex", date).then(result => { if (live) setLibrary(result); },
      e => { if (live) setError(errorMessage(e)); });
    return () => { live = false; };
  }, [date]);
  const run: Run = async action => {
    setError("");
    setStatus("");
    setPending(true);
    try { await action(); }
    catch (e) { setError(errorMessage(e)); }
    finally { setPending(false); }
  };
  function open(next: View) { setError(""); setStatus(""); setView(next); }
  function finish() { onClose(); onChanged(); }
  const showItem = async (id: number) => {
    open({ mode: "detail", item: await local<Item>("kitchenItem", { id }) });
  };
  const reload = async (message: string, templates = true) => {
    setLibrary(await local<Library>("kitchenIndex", date));
    open({ mode: templates ? "templates" : "foods" });
    setStatus(message);
  };
  const foods = library?.foods.filter(f => (f.description + " " + (f.brand ?? "")).toLowerCase().includes(query.toLowerCase().trim())) ?? [];
  const inTemplates = ["templates", "save", "apply"].includes(view.mode);
  const home = ["foods", "templates"].includes(view.mode);
  const title = view.mode === "form" ? (view.item ? "Edit " : "New ") + (view.recipe ? "recipe" : "food")
    : view.mode === "save" ? "Save template" : view.mode === "apply" ? "Use template" : view.mode === "detail"
      ? (view.item.recipe ? "Recipe" : "Custom food") : "Library";

  const back = () => open({ mode: inTemplates ? "templates" : "foods" });
  const saveDay = library?.meals.some(m => m.count) &&
    <button className={s.primary} data-sheet-action="main" onClick={() => open({ mode: "save" })}>+ Save meal or day</button>;
  const add = <>
    <button className={s.primary} data-sheet-action="main" onClick={() => open({ mode: "form", recipe: true })}>{phone ? "+ New Recipe" : "+ New recipe"}</button>
    <button data-sheet-action="" onClick={() => open({ mode: "form", recipe: false })}>{phone ? "+ New Food" : "+ New food"}</button>
  </>;
  const foot = phone && library && (view.mode === "foods" ? add : view.mode === "templates" && saveDay);

  return <ModalOverlay labelledBy={label} className={s.dialog} onClose={pending ? undefined : onClose} bare>
    {phone ? <SheetTitle id={label} icon="library" back={home ? undefined : back} note={formatPrimary(date)}>{title}</SheetTitle>
      : <header>
      <div><h2 id={label}>{title}</h2><small>{date}</small></div>
      <button aria-label="Close library" disabled={pending} onClick={onClose}>×</button>
    </header>}
    <div className={s.scroll} key={view.mode} data-sheet-body=""><fieldset disabled={pending} className={s.body}>
      {home ? <div className={s.switch}>
        <button aria-pressed={!inTemplates} onClick={() => open({ mode: "foods" })}>{phone ? "Foods & Recipes" : "Foods & recipes"}</button>
        <button aria-pressed={inTemplates} onClick={() => open({ mode: "templates" })}>Templates</button>
      </div> : !phone && <button className={s.back} onClick={back}>
        ← {inTemplates ? "Templates" : "Foods & recipes"}
      </button>}
      {pending && <p role="status">Working…</p>}
      {error && <p role="alert">{error}</p>}
      {status && <p role="status" className={s.total}>{status}</p>}
      {!library && !error && <p role="status">Loading library…</p>}
      {library && view.mode === "foods" && <>
        {!phone && <div className={s.actions}>{add}</div>}
        {library.foods.length ? <>
          <div className={s.search}>
            {phone && <DiaryIcon name="search" size={18} />}
            <input type="search" aria-label="Find saved foods" placeholder="Find saved foods" value={query}
              onChange={e => { setQuery(e.target.value); setLimit(30); }} />
          </div>
          <div className={s.rows}>{foods.slice(0, limit).map(f => <button className={s.line} key={f.id} data-recipe={f.recipe} onClick={() => run(() => showItem(f.id))}>
            {phone && <DiaryIcon name={f.recipe ? "bowl" : "snacks"} size={19} />}
            <span>{f.description}<small>{f.recipe ? "Recipe" : f.brand || "Custom food"}</small></span>
            <small>{phone ? <DiaryIcon name="right" /> : "Details →"}</small>
          </button>)}</div>
          {!foods.length && <p>No matching foods.</p>}
          {foods.length > limit && <button onClick={() => setLimit(n => n + 30)}>Show more</button>}
        </> : <p>Combine ingredients into a recipe or save a label. Both will appear in food search.</p>}
      </>}
      {library && view.mode === "form" && <FoodForm item={view.item} recipe={view.recipe} save={value => run(async () => {
        const id = await local<number>("kitchenSave", value);
        setLibrary(await local<Library>("kitchenIndex", date));
        setQuery("");
        await showItem(id);
        setStatus("Saved to your library.");
      })} />}
      {library && view.mode === "detail" && <LogFood item={view.item} meals={library.meals} date={date}
        edit={() => open({ mode: "form", recipe: view.item.recipe, item: view.item })}
        log={value => run(async () => { await local("addDiaryEntry", value); finish(); })}
        retire={() => run(async () => { await local("kitchenRetire", view.item); await reload("Removed from library.", false); })} />}
      {library && view.mode === "templates" && <>
        {!saveDay ? <p>Log foods on this date to save a new template.</p> : !phone && saveDay}
        <div className={s.rows}>{library.templates.map(t => <button className={s.line} key={t.id} onClick={() => open({ mode: "apply", template: t })}>
          <span>{t.name}<small>{isDay(t) ? "Day" : "Meal"} · {t.items.length} {t.items.length === 1 ? "food" : "foods"}</small></span>
          <small>{t.isDefault ? "Default" : !phone && "Use →"}{phone && <DiaryIcon name="right" />}</small>
        </button>)}</div>
        {!library.templates.length && <p>Save favorite meals or a whole day here to reuse the same foods and portions.</p>}
      </>}
      {library && view.mode === "save" && <form onSubmit={e => {
        e.preventDefault();
        const data = new FormData(e.currentTarget);
        run(async () => {
          await local("kitchenTemplate", { date, name: data.get("name"), meal: data.get("meal") || null });
          await reload("Template saved.");
        });
      }}>
        <label>Save from {date}<select name="meal">
          <option value="">Whole day</option>{options(library.meals.filter(m => m.count))}
        </select></label>
        <label>Template name<NameInput label="Template name" required name="name" autoFocus /></label>
        <p>Includes foods and portions. Activities, meal times and journal entries stay on their original date.</p>
        <button type="submit" className={s.primary}>Save template</button>
      </form>}
      {library && view.mode === "apply" && <TemplateDetail template={view.template} date={date} revision={revision} meals={library.meals}
        apply={(meal, replace, seen) => run(async () => {
          try {
            await local("kitchenApply", { id: view.template.id, date, meal, replace, ...(replace && { seen }) });
          } catch (e) {
            if (changedElsewhere(e)) onChanged();
            throw e;
          }
          finish();
        })}
        toggle={() => run(async () => {
          const clear = view.template.isDefault;
          await setDefaultTemplate(clear ? null : view.template.id);
          await reload(clear ? "Default cleared." : "Default saved.");
          onChanged();
        })}
        remove={() => run(async () => { await local("kitchenDelete", { id: view.template.id }); await reload("Template deleted."); })} />}
    </fieldset></div>
    {foot &&<fieldset disabled={pending} data-sheet-foot="">{foot}</fieldset>}
  </ModalOverlay>;
}
