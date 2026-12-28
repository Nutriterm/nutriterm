"use client";

import { useId, useState } from "react";
import type { NutrientRow } from "@/lib/nutrients";
import { NutrientRowDisplay, nutrientStatus, type Detail } from "./NutrientRowDisplay";
import { dispatchOpenNutrientTargetEditor } from "./NutrientTargetEditor";
import { Icon, sectionIcons } from "./SectionIcon";
import section from "./SectionIcon.module.css";
import { usePhone } from "../usePhone";
import styles from "./NutrientPanel.module.css";

type Group = { title: string; rows: NutrientRow[]; right?: boolean };
const filters = { all: "All", under: "Under", met: "Met", over: "Over UL", unrated: "Unrated" };
type Filter = keyof typeof filters;
const summaries = [
  ["met", "Met target", "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0ZM8 12l3 3 5-6", "Met"],
  ["under", "Under target", "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0ZM12 7v10m-4-4 4 4 4-4", "Under"],
  ["over", "Over limit", "M10.3 4a2 2 0 0 1 3.4 0l8 13.9a2 2 0 0 1-1.7 3H4a2 2 0 0 1-1.7-3zM12 9v5m0 3v.1", "Over Limit"],
] as const;

export function NutrientPanel({ groups, compact = false }: { groups: Group[]; compact?: boolean }) {
  const [filter, setFilter] = useState<Filter>("all");
  const [query, setQuery] = useState("");
  const [detail, setDetail] = useState<Detail>(null);
  // A phone folds away the diary's list, or the nutrient page's counts.
  const phone = usePhone();
  const [open, setOpen] = useState(!compact);
  const folded = phone && !open;
  const partId = useId();
  const search = query.trim().toLowerCase();
  const rows = groups.flatMap((group) => group.rows);
  const counts = { all: rows.length, under: 0, met: 0, over: 0, unrated: 0 };
  for (const row of rows) counts[nutrientStatus(row) ?? "unrated"]++;
  const rated = counts.all - counts.unrated;
  const visible = groups
    .map((group) => ({
      ...group,
      rows: group.rows.filter((row) =>
        (filter === "all" || (nutrientStatus(row) ?? "unrated") === filter)
        && row.info.name.toLowerCase().includes(search),
      ),
    }))
    .filter((group) => group.rows.length);
  const columns = [
    visible.filter((group) => !group.right),
    visible.filter((group) => group.right),
  ].filter((column) => column.length);

  function select(key: Filter) {
    setDetail(null);
    setFilter(key);
    if (compact && key !== "all") setOpen(true);
  }

  function fold() {
    setDetail(null);
    setFilter("all");
    setOpen(!open);
  }

  const chevron = <Icon path={open ? "m6 15 6-6 6 6" : "m6 9 6 6 6-6"} />;
  return (
    <div className={styles.panel} data-nutrient-overview={compact ? "diary" : "full"}>
      <div className={styles.summary} role="group" aria-label="Daily target overview"
        id={partId} hidden={folded && !compact}>
        {summaries.map(([key, label, path, short]) => (
          <button
            key={key}
            type="button"
            className={styles.stat}
            data-status={key}
            aria-label={`${label} (${counts[key]})`}
            aria-pressed={filter === key}
            onClick={() => select(filter === key ? "all" : key)}
          >
            <Icon path={path} />
            <strong>{counts[key]}</strong>
            <span>{phone ? short : label}</span>
          </button>
        ))}
        <div className={styles.share} aria-hidden="true" title={`${rated} rated ${rated === 1 ? "nutrient" : "nutrients"}`}>
          {summaries.map(([key]) => counts[key] > 0 && (
            <span key={key} data-status={key} style={{ flexGrow: counts[key] }} />
          ))}
        </div>
      </div>
      {phone && compact && (
        <button type="button" className={styles.disclose} aria-expanded={open} onClick={fold}>
          Daily Totals {chevron}
        </button>
      )}
      <div className={styles.toolbar} hidden={folded && compact}>
        <div role="group" aria-label="Filter nutrients by target" className={styles.filters} hidden={folded}>
          {(Object.keys(filters) as Filter[]).map((key) => (
            <button
              key={key}
              type="button"
              aria-pressed={filter === key}
              aria-label={`${filters[key]} (${counts[key]})`}
              title={key === "over" ? "Over the upper limit" : key === "unrated" ? "No target or no reported value" : undefined}
              onClick={() => select(key)}
            >
              {filters[key]} {key === "all" || key === "unrated" ? <span>{counts[key]}</span> : null}
            </button>
          ))}
        </div>
        {phone && (
          <button type="button" className={styles.targets} aria-haspopup="dialog" hidden={folded}
            onClick={() => dispatchOpenNutrientTargetEditor()}>Targets</button>
        )}
        <label className={styles.search}>
          <svg aria-hidden="true" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round">
            <circle cx="10" cy="10" r="6.5" />
            <path d="m15 15 6 6" />
          </svg>
          <input
            type="search"
            aria-label="Find nutrient"
            placeholder={phone ? "Search nutrients" : "Find nutrient"}
            autoComplete="off"
            value={query}
            onChange={(event) => {
              setDetail(null);
              setQuery(event.target.value);
            }}
          />
        </label>
        {phone && !compact && (
          <button type="button" className={styles.toggle} aria-expanded={open} aria-controls={partId}
            aria-label={`${open ? "Hide" : "Show"} nutrient filters`} onClick={fold}>
            <Icon path="M3 7h3m6 0h9M3 17h9m6 0h3M12 7a3 3 0 1 1-6 0 3 3 0 0 1 6 0Zm6 10a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z" />
            {chevron}
          </button>
        )}
      </div>
      {folded && compact ? null : !visible.length ? (
        <p role="status" className={styles.hint}>
          No matching nutrients for this day.{" "}
          <button type="button" className="text-accent underline" onClick={() => { select("all"); setQuery(""); }}>
            Clear filters
          </button>
        </p>
      ) : (
        <>
          <div className={styles.columns}>
            {columns.map((column) => (
              <div className={styles.column} key={column[0].right ? "right" : "left"}>
                {column.map(({ title, rows }) => (
                  <section key={title} className={`${styles.card} ${section.ink}`} data-section={rows[0].info.section}>
                    {title && (
                      <div className={styles.heading}>
                        <Icon path={sectionIcons[rows[0].info.section]} />
                        <h3>{title}</h3>
                        <span>{phone ? rows.length : <>{rows.length} {rows.length === 1 ? "nutrient" : "nutrients"}</>}</span>
                      </div>
                    )}
                    {rows.map((row) => (
                      <NutrientRowDisplay
                        key={row.info.id}
                        row={row}
                        compact={compact}
                        detail={detail?.id === row.info.id ? detail : null}
                        setDetail={setDetail}
                      />
                    ))}
                  </section>
                ))}
              </div>
            ))}
          </div>
          <p className={styles.hint}>
            {(phone ? "" : "Hover to see contributing foods. ") + "Select a nutrient for details or use the pencil to edit its target."}
            {" "}UL means upper limit. Unrated nutrients lack a target or a reported value.
            {rows.some((row) => row.customTarget) && " * marks your own target."}
            {rows.some((row) => row.coverage) && " +? marks a partial total. No data means none of the entries reported a value."}
          </p>
        </>
      )}
    </div>
  );
}
