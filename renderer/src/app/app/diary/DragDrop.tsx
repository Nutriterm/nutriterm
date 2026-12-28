"use client";

import { useContext, useEffect, useId, useLayoutEffect, useRef, useState, useTransition } from "react";
import { useRouter } from "next/navigation";
import {
  DndContext,
  DragOverlay,
  KeyboardSensor,
  PointerSensor,
  closestCorners,
  pointerWithin,
  useSensor,
  useSensors,
  type CollisionDetection,
} from "@dnd-kit/core";
import {
  SortableContext,
  sortableKeyboardCoordinates,
  useSortable,
  verticalListSortingStrategy,
} from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { leave, whenRead } from "@/lib/unsaved";
import { reorderMealEntries, reorderDailyMeals } from "./actions";
import { alertIfFailed } from "./action-result";
import { localDiary } from "../installed/mode";
import { usePhone } from "../usePhone";
import {
  EntryActions,
  AddToMealButton,
  DeleteMealButton,
  MealNameEditor,
} from "./DiaryActions";
import { ModalOverlay } from "./ModalOverlay";
import { DiaryIcon, mealIcon } from "./DiaryIcon";
import { MealTime } from "./MealTime";
import { RowCheck, RowSelection } from "./RowSelection";
import { SheetTitle } from "./SheetControls";
import { EntryAmount, EntryDetails, EntryValues, foodName, MacroBar, MealCalories } from "./MealDetails";
import { openMeals, useOpenMeals } from "./MealsHeading";
import { MEAL_SORT_PREFIX, moveItem, type EntryItem, type MealGroup } from "./mealOrder";
import styles from "./Meals.module.css";

type Props = {
  date: string;
  meals: MealGroup[];
  allMeals: string[];
};

// A food and its meal overlap. Prefer the row under the pointer, falling
// back to its card to append, including when the destination is empty.
// A meal can only drop on another meal, never on one of its food rows.
const collisionDetection: CollisionDetection = (args) => {
  const isMeal = (id: string | number) => String(id).startsWith(MEAL_SORT_PREFIX);
  const mealDrag = isMeal(args.active.id);
  const candidates = mealDrag
    ? args.droppableContainers.filter((item) => isMeal(item.id))
    : args.droppableContainers;
  const options = { ...args, droppableContainers: candidates };
  if (!args.pointerCoordinates) return closestCorners(options);
  const hits = pointerWithin(options);
  const entry = hits.find((item) => !isMeal(item.id));
  return entry ? [entry] : hits;
};

type MoveByKey = (event: React.KeyboardEvent, id: string) => void;
type Move = (id: string, target: Parameters<typeof moveItem>[2]) => void;

export function DiaryMealsBoard({ date, meals, allMeals }: Props) {
  const router = useRouter();
  const [pending, startTransition] = useTransition();
  const [activeId, setActiveId] = useState<string | null>(null);
  const [preview, setPreview] = useState<{ source: MealGroup[]; next: MealGroup[] } | null>(null);
  const shown = preview?.source === meals ? preview.next : meals;
  const board = useRef<HTMLDivElement>(null);
  const focusAfterMove = useRef<string | null>(null);
  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 4 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );

  // Crossing into a different list remounts the food. Keep Alt+arrows
  // working from its new position without moving focus on pointer drops.
  useLayoutEffect(() => {
    const id = focusAfterMove.current;
    if (!id) return;
    focusAfterMove.current = null;
    if (document.activeElement?.closest("[data-modal-panel]")) return;
    const buttons = board.current?.querySelectorAll<HTMLButtonElement>("[data-entry]");
    Array.from(buttons ?? []).find((b) => b.dataset.entry === id)?.focus();
  }, [shown]);

  function move(id: string, target: Parameters<typeof moveItem>[2]) {
    if (pending || board.current?.closest("[inert]")) return;
    const change = moveItem(shown, id, target);
    if (!change) return;
    const { next, orders, moved } = change;
    if (orders && "step" in target) focusAfterMove.current = id;
    if (moved) openMeals([moved.to]);
    setPreview({ source: meals, next });
    startTransition(async () => {
      const result = orders
        ? await reorderMealEntries({ orders, ...(localDiary && { moved }) })
        : await reorderDailyMeals({ date, orderedMealNames: next.map((m) => m.meal) });
      if (alertIfFailed(result)) setPreview(null);
      router.refresh();
    });
  }

  const moveByKey: MoveByKey = (event, id) => {
    if (!event.altKey || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
    event.preventDefault();
    if (!event.repeat && !activeId) move(id, { step: event.key === "ArrowUp" ? -1 : 1 });
  };

  const mealDrag = activeId?.startsWith(MEAL_SORT_PREFIX);
  const activeMeal = mealDrag
    ? shown.find((m) => MEAL_SORT_PREFIX + m.meal === activeId)
    : undefined;
  const activeEntry = activeId && !mealDrag
    ? shown.flatMap((m) => m.entries).find((e) => e.id === activeId)
    : undefined;

  // An explicit context id stabilizes dnd-kit's aria-describedby during
  // hydration. The server, first paint and interactive view share one DOM.
  return (
    <DndContext
      id="diary-dnd"
      sensors={sensors}
      collisionDetection={collisionDetection}
      onDragStart={({ active }) => setActiveId(String(active.id))}
      onDragCancel={() => setActiveId(null)}
      onDragEnd={({ active, over }) => {
        setActiveId(null);
        if (over) move(String(active.id), { over: String(over.id) });
      }}
    >
      <SortableContext
        items={shown.map((m) => MEAL_SORT_PREFIX + m.meal)}
        strategy={verticalListSortingStrategy}
      >
        <div className={styles.board} ref={board} aria-busy={pending}>
          {shown.map((group, index) => (
            <MealCard
              key={group.meal}
              date={date}
              group={group}
              first={!index}
              allMeals={allMeals}
              moveByKey={moveByKey}
              move={move}
            />
          ))}
        </div>
      </SortableContext>
      <DragOverlay>
        {activeMeal && (
          <div className={`${styles.card} ${styles.overlay} ${styles.header}`}>
            <Grip />
            <b className={styles.title}>{activeMeal.meal}</b>
            {!!activeMeal.entries.length && <MealCalories kcal={activeMeal.mealMacros.kcal} />}
          </div>
        )}
        {activeEntry && (
          <div className={`${styles.card} ${styles.overlay} ${styles.entry}`}>
            <Grip />
            <EntryDetails entry={activeEntry} />
          </div>
        )}
      </DragOverlay>
    </DndContext>
  );
}

function Grip() {
  return (
    <svg aria-hidden="true" width="14" height="16" viewBox="0 0 14 16" fill="currentColor">
      <circle cx="4" cy="3" r="1.25" /><circle cx="10" cy="3" r="1.25" />
      <circle cx="4" cy="8" r="1.25" /><circle cx="10" cy="8" r="1.25" />
      <circle cx="4" cy="13" r="1.25" /><circle cx="10" cy="13" r="1.25" />
    </svg>
  );
}

function MoveHandle({ sortable, name, moveByKey, icon }: {
  sortable: ReturnType<typeof useSortable>;
  name: string;
  moveByKey: MoveByKey;
  icon?: ReturnType<typeof mealIcon>;
}) {
  const { attributes, listeners, setActivatorNodeRef, index, items } = sortable;
  return (
    <button
      {...attributes}
      {...listeners}
      ref={setActivatorNodeRef}
      type="button"
      className={styles.grip}
      title="Drag to move or press Alt+↑/↓"
      aria-label={`Move ${name}`}
      aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
      onKeyDown={(event) => {
        moveByKey(event, String(items[index]));
        if (!event.defaultPrevented) listeners?.onKeyDown?.(event);
      }}
    >
      {icon && <DiaryIcon name={icon} size={19} />}
      <Grip />
    </button>
  );
}

function MealCard({ date, group, first, allMeals, moveByKey, move }: {
  date: string;
  group: MealGroup;
  first: boolean;
  allMeals: string[];
  moveByKey: MoveByKey;
  move: Move;
}) {
  const { meal, mealMacros, entries } = group;
  const phone = usePhone();
  const selection = useContext(RowSelection);
  const pasteInto = selection?.pasteInto;
  const isOpen = useOpenMeals()(meal, first);
  // A phone folds meals away, except while rows are chosen or pasted.
  const folds = phone && !selection?.active && pasteInto === undefined;
  const folded = folds && !isOpen;
  const icon = mealIcon(meal);
  const listId = useId();
  const sortable = useSortable({ id: MEAL_SORT_PREFIX + meal });
  const { setNodeRef, transform, transition, isDragging, isOver } = sortable;

  // What has just been logged is shown.
  const count = useRef(entries.length);
  useEffect(() => {
    if (entries.length > count.current) openMeals([meal]);
    count.current = entries.length;
  }, [entries.length, meal]);

  return (
    <section
      ref={setNodeRef}
      aria-label={meal}
      data-meal={icon}
      data-folded={folded || undefined}
      data-paste-target={pasteInto === undefined ? undefined : pasteInto === meal}
      className={styles.card}
      data-over={isOver && !isDragging}
      style={{ transform: CSS.Transform.toString(transform), transition, opacity: isDragging ? 0.4 : 1 }}
    >
      <div className={styles.header} data-diary-row={"meal:" + meal} tabIndex={-1}>
        <RowCheck row={`meal:${meal}`} label={meal} />
        <MoveHandle sortable={sortable} name={`meal ${meal}`} moveByKey={moveByKey} icon={icon} />
        {phone && pasteInto === undefined && (
          <h2 className={styles.fold}>
            <button type="button" aria-expanded={!folded} aria-controls={listId} disabled={!folds}
              onClick={() => openMeals([meal], folded)}>
              <span>{meal}</span>
              {group.time && <time dateTime={group.time}>{group.time}</time>}
              {folds && <DiaryIcon name="down" size={13} />}
            </button>
          </h2>
        )}
        {/* On a phone these are under Manage Meals. */}
        <h2 className={styles.title}>
          {pasteInto !== undefined
            ? <button type="button" data-choose-meal="" aria-label={`Choose ${meal} for paste`}
                aria-pressed={pasteInto === meal}>{meal}</button>
            : <MealNameEditor date={date} meal={meal} />}
        </h2>
        <DeleteMealButton date={date} meal={meal} entryCount={entries.length} revision={group.revision} />
        <MealTime key={date} date={date} meal={meal} time={group.time} />
        {!!entries.length && <MealCalories kcal={mealMacros.kcal} />}
        <AddToMealButton date={date} meals={allMeals} meal={meal} />
      </div>
      {!!entries.length && !folded && <MacroBar meal={meal} totals={mealMacros} />}
      <SortableContext items={entries.map((e) => e.id)} strategy={verticalListSortingStrategy}>
        <ul id={listId} aria-label={`${meal} entries`} className={styles.entries} hidden={folded}>
          {entries.length ? entries.map((entry) => (
            <FoodRow
              key={entry.id}
              entry={entry}
              currentMeal={meal}
              allMeals={allMeals}
              moveByKey={moveByKey}
              move={move}
            />
          )) : (
            <li className={styles.empty}>
              {pasteInto !== undefined
                ? <button type="button" data-choose-meal="" aria-pressed={pasteInto === meal}>
                    {pasteInto === meal ? "Ready to paste here" : "Choose for paste"}
                  </button>
                : <AddToMealButton date={date} meals={allMeals} meal={meal} empty />}
            </li>
          )}
        </ul>
      </SortableContext>
    </section>
  );
}

function FoodRow({ entry, currentMeal, allMeals, moveByKey, move }: {
  entry: EntryItem;
  currentMeal: string;
  allMeals: string[];
  moveByKey: MoveByKey;
  move: Move;
}) {
  const phone = usePhone();
  const [editing, setEditing] = useState(false);
  const [moving, setMoving] = useState(false);
  const sortable = useSortable({ id: entry.id, disabled: editing });
  const { setNodeRef, transform, transition, isDragging, isOver, activeIndex } = sortable;
  return (
    <li
      ref={setNodeRef}
      className={styles.entry}
      data-diary-row={"entry:" + entry.id}
      inert={entry.id.startsWith("new-")} // Until the diary has given it an ID.
      tabIndex={-1}
      data-insert={isOver && activeIndex === -1}
      style={{ transform: CSS.Transform.toString(transform), transition, opacity: isDragging ? 0.4 : 1 }}
    >
      <RowCheck row={`entry:${entry.id}`} label={foodName(entry)} />
      <MoveHandle sortable={sortable} name={foodName(entry)} moveByKey={moveByKey} />
      <EntryDetails
        entry={entry}
        // Its new meal has a row of its own.
        edit={() => moving ? whenRead(() => document.querySelector<HTMLElement>(`[data-entry="${entry.id}"]`)?.click())
          : setEditing(true)}
        move={(event) => moveByKey(event, entry.id)}
      />
      <EntryAmount entry={entry} />
      {editing && (
        <EntryEditModal title={foodName(entry)} subtitle={entry.foodBrand} icon={mealIcon(currentMeal)}
          onClose={() => setEditing(false)}>
          {phone && (
            <div className={styles.sheet}>
              <EntryValues macros={entry.macros} />
              {([-1, 1] as const).map((step) => (
                <button key={step} type="button" data-step={step}
                  aria-label={`Move ${foodName(entry)} ${step < 0 ? "up" : "down"}`}
                  onClick={() => leave(() => move(entry.id, { step }))}>
                  <DiaryIcon name="down" size={15} />
                </button>
              ))}
            </div>
          )}
          <EntryActions
            entryId={entry.id}
            foodId={entry.foodId}
            currentGrams={entry.gramWeight}
            perServing={entry.perServing}
            currentQty={entry.servingQty}
            currentUnit={entry.servingUnit}
            currentMeal={currentMeal}
            allMeals={allMeals}
            open
            onOpenChange={setEditing}
            onMoving={setMoving}
          />
        </EntryEditModal>
      )}
    </li>
  );
}

function EntryEditModal({
  title,
  subtitle,
  icon,
  onClose,
  children,
}: {
  title: string;
  subtitle?: string | null;
  icon: ReturnType<typeof mealIcon>;
  onClose: () => void;
  children: React.ReactNode;
}) {
  const titleId = useId();
  const phone = usePhone();
  return (
    <ModalOverlay
      onClose={onClose}
      labelledBy={titleId}
      bare
      className="w-full max-w-md"
    >
      {phone ? <SheetTitle id={titleId} icon={icon} note={subtitle}>{title}</SheetTitle> : (
        <div className="px-4 py-3 border-b border-border/50">
          <h2 id={titleId} className="text-sm font-semibold truncate">
            {title}
          </h2>
          {subtitle && (
            <div className="text-xs text-text-dim truncate mt-0.5">
              {subtitle}
            </div>
          )}
        </div>
      )}
      {children}
    </ModalOverlay>
  );
}
