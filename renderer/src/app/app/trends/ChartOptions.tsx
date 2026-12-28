"use client";

import { useId, useState } from "react";
import { createPortal } from "react-dom";
import { ModalOverlay } from "../diary/ModalOverlay";
import styles from "./ChartOptions.module.css";
import traces from "./Traces.module.css";

const fills = ["Fade", "Tint", "Line", "Dots", "Bars"] as const;
const guides = ["Original", "Soft", "Ticks", "Solo"] as const;
export type ChartStyle = { fill: typeof fills[number]; zero: boolean; guide: typeof guides[number] };
export const defaultChart: ChartStyle = { fill: "Fade", zero: false, guide: "Original" };
export const styleKey = (focus: boolean) => "nutriterm.trends." + (focus ? "focus" : "overview") + ".style";

export function loadChart(raw: string | null, wasDotted: boolean): ChartStyle {
  try {
    const saved = JSON.parse(raw || "null");
    if (saved && fills.includes(saved.fill) && guides.includes(saved.guide) && typeof saved.zero === "boolean") {
      return { fill: saved.fill, zero: saved.zero, guide: saved.guide };
    }
  } catch { /* An invalid preference only affects presentation. */ }
  return wasDotted ? { ...defaultChart, fill: "Dots" } : defaultChart;
}
export function cycle(style: ChartStyle, key: string): ChartStyle {
  if (key === "f") return { ...style, fill: fills[(fills.indexOf(style.fill) + 1) % fills.length] };
  if (key === "c") return { ...style, guide: guides[(guides.indexOf(style.guide) + 1) % guides.length] };
  return { ...style, zero: !style.zero };
}

function Sample({ fill }: Pick<ChartStyle, "fill">) {
  const id = useId();
  const line = "M1 21 12 10 23 16 35 4 46 11 57 7";
  return <svg aria-hidden="true" width="58" height="26" viewBox="0 0 58 26" fill="none">
    <defs><linearGradient id={id} x2="0" y2="1">
      <stop stopColor="currentColor" stopOpacity=".65" />
      <stop offset="1" stopColor="currentColor" stopOpacity=".04" />
    </linearGradient></defs>
    {fill === "Bars" ? [6,15,9,21,14,18].map((height,i) =>
      <rect key={i} x={i * 10 + 1} width="6" y={25 - height} height={height} rx="1" fill="currentColor" />
    ) : <>
      {(fill === "Fade" || fill === "Tint") && <path d={line + "V25H1Z"}
        fill={fill === "Fade" ? "url(#" + id + ")" : "currentColor"} opacity={fill === "Fade" ? 1 : .24} />}
      <path d={line} stroke="currentColor" strokeWidth="2" strokeLinecap="round"
        strokeDasharray={fill === "Dots" ? ".1 4" : undefined} />
    </>}
  </svg>;
}

const hint = {
  Original: "A vertical guide follows the selected date across all charts.",
  Soft: "A faint guide runs from each reading down to the date axis.",
  Ticks: "Short ticks mark the selected date at the bottom of each plot.",
  Solo: "Only the active chart follows the cursor. Others show the end of the range.",
};

export function ChartOptions({ value, focus, change }: {
  value: ChartStyle; focus: boolean; change: (value: ChartStyle) => void;
}) {
  const [open, show] = useState(false);
  const heading = useId();
  return <>
    <button type="button" className={traces.dots} aria-label="Chart style" aria-haspopup="dialog"
      onClick={() => show(true)}>
      <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" stroke="currentColor"
        fill="none" strokeWidth="1.7" strokeLinecap="round">
        <path d="M3 6h4m5 0h9M3 18h10m5 0h3"/><circle cx="9.5" cy="6" r="2.5"/><circle cx="15.5" cy="18" r="2.5"/>
      </svg>Style
    </button>
    {open && createPortal(
      <ModalOverlay labelledBy={heading} onClose={() => show(false)} className="w-full max-w-lg">
        <div className={styles.options}>
          <h2 id={heading}>{focus ? "Focus" : "Overview"} chart style</h2>
          <fieldset><legend>Drawing <kbd>F</kbd></legend>
            <div>{fills.map(fill => <button key={fill} type="button" aria-pressed={value.fill === fill}
              onClick={() => change({ ...value, fill })}>
              <Sample fill={fill} />{fill}
            </button>)}</div>
          </fieldset>
          <fieldset><legend>Scale <kbd>Y</kbd></legend>
            <div>{[false, true].map(zero => <button key={String(zero)} type="button" aria-pressed={value.zero === zero}
              onClick={() => change({ ...value, zero })}>{zero ? "Include zero" : "Fit readings"}</button>)}</div>
          </fieldset>
          <fieldset><legend>Cursor guide <kbd>C</kbd></legend>
            <div>{guides.map(guide => <button key={guide} type="button" aria-pressed={value.guide === guide}
              onClick={() => change({ ...value, guide })}>{guide === "Original" ? "Full" : guide}</button>)}</div>
          </fieldset>
          <p>{hint[value.guide]}</p>
          <footer><button type="button" onClick={() => change(defaultChart)}>Reset style</button>
            <button type="button" onClick={() => show(false)}>Done</button></footer>
        </div>
      </ModalOverlay>, document.querySelector(".desktop-shell") ?? document.body,
    )}
  </>;
}
