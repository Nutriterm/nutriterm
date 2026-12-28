"use client";

import { useCallback, useEffect, useRef, useState, useTransition, type Dispatch, type SetStateAction } from "react";
import { useRouter, useSearchParams } from "next/navigation";
import type { NutrientSection } from "@/lib/nutrients";
import { leave, whenRead } from "@/lib/unsaved";
import { resetAllNutrientTargets } from "./actions";
import { alertIfFailed, confirmAction } from "../diary/action-result";
import { DiaryIcon } from "../diary/DiaryIcon";
import { DialogButton, DialogEmpty, DialogFrame, DialogList, DialogSearch, keepField } from "../DialogFrame";
import frame from "../DialogFrame.module.css";
import { NumberInput } from "../NumberInput";
import { Icon, sectionIcons } from "./SectionIcon";
import section from "./SectionIcon.module.css";
import styles from "./NutrientTargetEditor.module.css";
import { shortNumber, useTargetInput } from "./useTargetInput";

/**
 * Open the nutrient-targets editor from anywhere in the page tree.
 * NutrientRowDisplay dispatches this so the user can click any row on
 * the nutrients page and land in the editor focused on that nutrient
 * (parity with the TUI dashboard's click-to-edit behavior). Using a
 * custom event keeps the row component and the editor decoupled —
 * neither needs to know about the other's React state.
 */
export const OPEN_NUTRIENT_TARGET_EDITOR_EVENT =
  "nutriterm:open-nutrient-target-editor";

export type OpenNutrientTargetEditorDetail = {
  /** Nutrient ID to pre-filter the editor to. Optional. */
  nutrientId?: string;
};

export function dispatchOpenNutrientTargetEditor(
  detail: OpenNutrientTargetEditorDetail = {},
): void {
  if (typeof window === "undefined") return;
  window.dispatchEvent(
    new CustomEvent<OpenNutrientTargetEditorDetail>(
      OPEN_NUTRIENT_TARGET_EDITOR_EVENT,
      { detail },
    ),
  );
}

type NutrientRow = {
  inactiveMacro?: boolean;
  id: string;
  name: string;
  unit: string;
  defaultRda: number | null;
  defaultUl: number | null;
  currentRda: number | null;
  currentUl: number | null;
  section: string;
};

/** Rows whose text isn't in the diary yet, and whether saving it failed. */
type Unsaved = Record<string, boolean>;

// Section → label ordering mirrors the Nutrients page layout so the
// editor reads top-to-bottom in the same order users see the data.
const SECTION_ORDER: Array<{ key: NutrientSection; label: string }> = [
  { key: "summary", label: "Macros" },
  { key: "fats", label: "Fats" },
  { key: "carbs", label: "Carbs" },
  { key: "essential_aa", label: "Essential Amino Acids" },
  { key: "other_aa", label: "Other Amino Acids" },
  { key: "vitamins", label: "Vitamins" },
  { key: "carotenoids", label: "Choline & Carotenoids" },
  { key: "minerals", label: "Minerals" },
  { key: "other", label: "Other" },
];

export function NutrientTargetEditor({
  nutrients,
  hideTrigger = false,
}: {
  nutrients: NutrientRow[];
  /**
   * When true, the "Edit targets" trigger button isn't rendered —
   * only the modal (which still opens via the cross-component event
   * or the `?edit=<id>` URL param). Used on pages like /app/diary
   * that want click-to-edit on nutrient rows but don't want a
   * separate trigger button cluttering the layout.
   */
  hideTrigger?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const [group, setGroup] = useState("");
  // Whose targets were edited when only those were asked for. A row that
  // was just reset stays where it is.
  const [edited, setEdited] = useState<string[] | null>(null);
  const [unsaved, setUnsaved] = useState<Unsaved>({});
  const search = useRef<HTMLInputElement>(null);
  const [isPending, startTransition] = useTransition();
  const router = useRouter();
  const searchParams = useSearchParams();

  const show = useCallback((name: string) => {
    setFilter(name);
    setGroup("");
    setEdited(null);
  }, []);

  // `?edit=<nutrient_id>` opens the editor pre-filtered to that
  // nutrient. Used by the diary's NutrientSidebar — clicking a row
  // there navigates here with the param. Strips the param from the
  // URL afterwards so a refresh doesn't re-open the modal.
  useEffect(() => {
    const editId = searchParams.get("edit");
    if (!editId) return;
    show(nutrients.find((n) => n.id === editId)?.name ?? "");
    setOpen(true);
    // Clean the URL — same path, no `?edit=` — so refreshes start
    // fresh and the URL bar isn't sticky.
    const next = new URLSearchParams(searchParams.toString());
    next.delete("edit");
    const qs = next.toString();
    router.replace(qs ? `/app/nutrients?${qs}` : "/app/nutrients");
    // Intentionally NOT depending on searchParams — we only want this
    // to fire on first mount when the param is present. Subsequent
    // searchParams changes (e.g. date picker query strings) shouldn't
    // re-open the editor.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Listen for the cross-component "open editor" signal that
  // NutrientRowDisplay fires when the user clicks a row. The event
  // detail carries the nutrient ID; we look up the name to seed the
  // filter so that nutrient is the only one visible after opening.
  // This mirrors the TUI's "click nutrient → land in editor" UX.
  useEffect(() => {
    const onOpen = (e: Event) => {
      const detail = (e as CustomEvent<OpenNutrientTargetEditorDetail>).detail;
      show(nutrients.find((n) => n.id === detail?.nutrientId)?.name ?? "");
      whenRead(() => setOpen(true));
    };
    window.addEventListener(OPEN_NUTRIENT_TARGET_EDITOR_EVENT, onOpen);
    return () =>
      window.removeEventListener(OPEN_NUTRIENT_TARGET_EDITOR_EVENT, onOpen);
  }, [nutrients, show]);

  function handleReset() {
    startTransition(async () => {
      if (!await confirmAction("Reset all nutrient targets to defaults?")) return;
      if (alertIfFailed(await resetAllNutrientTargets())) return;
      setEdited(ids => ids && []);
      router.refresh();
    });
  }

  // The trigger stays mounted under the open editor so the dialog can
  // hand focus back to it on close.
  const trigger = hideTrigger ? null : (
    <button
      type="button"
      aria-haspopup="dialog"
      onClick={() => whenRead(() => setOpen(true))}
      className="inline-flex items-center gap-1.5 rounded-xl border border-border bg-surface/30 px-3 py-1.5 text-xs text-text-dim hover:bg-surface hover:text-accent hover:border-accent/40 transition"
    >
      <svg
        aria-hidden="true"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
        className="w-3.5 h-3.5"
      >
        <path d="M12 20h9" />
        <path d="M16.5 3.5a2.121 2.121 0 0 1 3 3L7 19l-4 1 1-4 12.5-12.5z" />
      </svg>
      Edit targets
    </button>
  );

  if (!open) return trigger;
  const text = filter.trim().toLowerCase();
  const shown = nutrients.filter(n => n.id in unsaved ||
    (n.name.toLowerCase().includes(text) && (!group || n.section === group) &&
      (!edited || isEdited(n) || edited.includes(n.id))));
  const customized = nutrients.filter(isEdited);
  const failed = Object.values(unsaved).filter(Boolean).length;
  const close = () => leave(() => {
    setOpen(false);
    setEdited(ids => ids && []);
  });

  return (
    <>
      {trigger}
      <DialogFrame title="Custom Nutrient Targets" icon={<DiaryIcon name="sliders" size={20} />} size="wide" onClose={close}
        footer={<>
          <DialogButton look="quiet" icon="reset" disabled={isPending} onClick={handleReset}>Reset all</DialogButton>
          <span role="status" className={styles.status} data-failed={failed > 0 || undefined}>
            {failed > 0 ? `${failed} unsaved ${failed === 1 ? "change" : "changes"}`
              : nutrients.some(n => n.inactiveMacro) && "Macro targets apply in Profile → Targets."}
          </span>
          <DialogButton look="primary" icon="check" onMouseDown={keepField} onClick={close}>Done</DialogButton>
        </>}>
        <div className={frame.tools}>
          <DialogSearch field={search} value={filter} onValue={setFilter}
            placeholder="Find a nutrient" aria-label="Filter nutrients" />
          <select aria-label="Nutrient group" value={group} onChange={event => setGroup(event.target.value)}>
            <option value="">All groups</option>
            {SECTION_ORDER.map(({ key, label }) => <option key={key} value={key}>{label}</option>)}
          </select>
          <DialogButton icon="pencil" aria-pressed={!!edited}
            onClick={() => setEdited(edited ? null : customized.map(n => n.id))}>
            Edited{customized.length > 0 && ` ${customized.length}`}
          </DialogButton>
        </div>
        <div className={`${frame.labels} ${styles.row}`}>
          <span>Nutrient</span>
          <span title="RDA">Daily target</span>
          <span title="UL">Upper limit</span>
          <span>Unit</span>
        </div>
        <DialogList about={[text, group, !!edited].join()}>
          {SECTION_ORDER.map(({ key, label }) => {
            const items = shown.filter(n => n.section === key);
            return items.length > 0 && (
              <section key={key} className={section.ink} data-section={key}>
                <h3 className={styles.group}><Icon path={sectionIcons[key]} />{label}</h3>
                {items.map(n => <TargetInput key={n.id} nutrient={n} onUnsaved={setUnsaved} />)}
              </section>
            );
          })}
          {shown.length === 0 && (
            <DialogEmpty title={edited ? "No edited targets here" : "No matching nutrients"}>
              <DialogButton look="link" onClick={() => show("")}>Clear filters</DialogButton>
            </DialogEmpty>
          )}
        </DialogList>
      </DialogFrame>
    </>
  );
}

const isEdited = (n: NutrientRow) => n.currentRda !== n.defaultRda || n.currentUl !== n.defaultUl;

function TargetInput({ nutrient, onUnsaved }: {
  nutrient: NutrientRow;
  onUnsaved: Dispatch<SetStateAction<Unsaved>>;
}) {
  const {
    rda, ul, isPending, rdaIsCustom, ulIsCustom,
    anyCustom, resetBoth, unsaved, failed, retry,
  } = useTargetInput(nutrient);
  const { id, name, unit } = nutrient;
  useEffect(() => {
    if (!unsaved) return;
    onUnsaved(rows => ({ ...rows, [id]: !!failed }));
    return () => onUnsaved(rows => Object.fromEntries(Object.entries(rows).filter(([row]) => row !== id)));
  }, [unsaved, failed, id, onUnsaved]);

  return (
    <div className={styles.target} data-edited={anyCustom || undefined} data-pending={isPending || undefined}>
      <div className={styles.row}>
        <span>{name}</span>
        {([
          [rda, "Daily target", "RDA", nutrient.defaultRda, rdaIsCustom],
          [ul, "Upper limit", "UL", nutrient.defaultUl, ulIsCustom],
        ] as const).map(([input, label, short, usual, custom]) => (
          <NumberInput
            key={short}
            {...input.props}
            onKeyDown={e => {
              if (e.key === "Enter") void input.commit();
              if (e.key === "Escape") input.discard();
            }}
            step="any"
            min="0"
            placeholder="—"
            aria-label={`${label} for ${name} (${unit})`}
            title={`${short} · ${usual === null ? "no default" : `default ${shortNumber(String(usual))}`}`}
            data-custom={custom || undefined}
            aria-invalid={!!input.failed || undefined}
          />
        ))}
        <small>{unit}</small>
        {anyCustom && (
          <button type="button" onClick={resetBoth} aria-label={`Reset ${name} to defaults`} title="Reset to defaults">
            <DiaryIcon name="reset" size={15} />
          </button>
        )}
      </div>
      {failed && (
        <p className={frame.error} data-unsaved="">
          <span>{name} didn’t save.{failed !== "Retry" && ` ${failed}.`}</span>
          <DialogButton look="link" disabled={isPending} onMouseDown={keepField}
            onClick={() => void retry()}>Retry</DialogButton>
        </p>
      )}
    </div>
  );
}
