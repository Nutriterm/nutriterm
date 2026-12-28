"use client";

import { useEffect, useRef, useState, type ReactNode } from "react";
import { local } from "../../../../local-desktop/diary";
import { barcodeCandidates } from "./Barcode";
import { useOnlineLookup } from "./onlineBarcode";

type Label = { name: string; brand: string; nutrients: Record<string, number> };
export type BarcodeProduct = Label & {
  code: string;
  // Only a label from the site can be per 100 ml, name its serving or lack nutrients.
  online?: boolean;
  per?: "g" | "ml";
  serving?: number | null;
};

// Avoid displaying binary float tails without rounding trace amounts to zero.
export function labelValue(amount: number | undefined) {
  if (amount == null) return "";
  return String(Number(amount < 0.01 ? amount.toPrecision(3) : amount.toFixed(2)));
}
const button = "flex items-center justify-center rounded-lg border min-h-10 px-4 py-2 text-sm font-semibold transition-colors disabled:opacity-60";
const secondary = button + " border-foreground/35 bg-foreground/[0.07] text-foreground hover:bg-foreground/15";
const primary = button + " border-accent/60 text-accent bg-accent/10 hover:bg-accent/20";

export function BarcodeCredit({ online }: { online?: boolean }) {
  return <details className="text-xs leading-relaxed text-text-dim">
    <summary className="cursor-pointer py-1">Open Food Facts · ODbL</summary>
    <p className="[overflow-wrap:anywhere]">{!online && "Lethio build 19 · "}© Open Food Facts contributors.
      Contains information from Open Food Facts (https://world.openfoodfacts.org), which is made available
      under the Open Database License (ODbL) 1.0 (https://opendatacommons.org/licenses/odbl/1-0/).</p>
  </details>;
}

// Mounted only for a validated code without a local match. A new search
// disposes its own reads.
export function BarcodeLibrary({ barcode, onCreate }: {
  barcode: string; onCreate: (product?: BarcodeProduct) => void;
}) {
  const [checked, setChecked] = useState(false);
  const [products, setProducts] = useState<BarcodeProduct[]>([]);
  const panel = useRef<HTMLDivElement>(null);
  const online = useOnlineLookup(barcode, checked && !products.length);

  useEffect(() => {
    let active = true;
    async function check() {
      const matches: BarcodeProduct[] = [];
      try {
        if ((await local<{ state: string }>("barcodeStatus")).state === "ready") {
          for (const code of barcodeCandidates(barcode)) {
            const label = await local<Label | null>("barcodeLookup", code);
            if (label) matches.push({ ...label, code });
          }
        }
      } catch { /* Settings says what is wrong with the download. */ }
      if (!active) return;
      setProducts(matches);
      setChecked(true);
    }
    void check();
    return () => { active = false; };
  }, [barcode]);

  const found = products.length ? products : online.state === "found" ? online.products : [];
  const state = found.length ? "found" : checked ? online.state : online.always ? "looking" : "checking";
  const named = online.products[0];
  const ask = (look: () => Promise<void>) => () => {
    panel.current?.focus({ preventScroll: true });
    void look();
  };
  const title = (text: string) =>
    <span role="status" className="text-base font-semibold text-foreground [overflow-wrap:anywhere]">{text}</span>;
  const note = (text: string) => <p className="text-xs text-text-dim">{text}</p>;
  const add = (label: ReactNode, look = primary) =>
    <button type="button" className={look} data-sheet-action={look === primary ? "main" : ""}
      onClick={() => onCreate(state === "unlabelled" ? named : undefined)}>
      <span aria-hidden="true">+&nbsp;</span>{label}
    </button>;
  return <div ref={panel} tabIndex={-1} aria-busy={state === "looking" || state === "checking"}
    className="mx-auto flex w-full max-w-sm min-h-full flex-col items-stretch justify-center gap-2.5 py-3 text-center text-sm outline-none">
    {state === "looking" && <>
      {title("Looking up…")}
      <div aria-hidden="true" className="grid grid-cols-[38px_1fr] items-center gap-x-3 gap-y-1.5 rounded-lg border border-foreground/10 p-3 motion-safe:animate-pulse">
        <span className="row-span-2 h-[38px] rounded-lg bg-foreground/10" />
        <span className="h-3 rounded-full bg-foreground/10" />
        <span className="h-2 w-3/5 rounded-full bg-foreground/10" />
      </div>
    </>}
    {state === "idle" && <>
      {title("Look up packages online?")}
      {note("Gets the label from Open Food Facts. Only the barcode is sent.")}
      <button type="button" className={primary} data-sheet-action="main" onClick={ask(online.lookUpAlways)}>Always look up online</button>
      <button type="button" className={secondary} data-sheet-action="" onClick={ask(() => online.lookUp("tap"))}>Just this once</button>
      <button type="button" className="mx-auto min-h-8 px-2 text-xs text-accent hover:underline max-[760px]:min-h-11 max-[760px]:text-[13px]"
        onClick={() => onCreate()}>Add from the label instead</button>
    </>}
    {state === "missing" && <>
      {title("This one’s new")}
      {note("Add its label once. After that, every search opens it.")}
      {add("Add from the label")}
    </>}
    {state === "unlabelled" && <>
      {title([named.name, named.brand].filter(Boolean).join(" · ") || "Nutrition is missing")}
      {note("Add the nutrition from its label.")}
      {add("Add nutrition")}
    </>}
    {(state === "failed" || state === "limited") && <>
      {title(state === "failed" ? "No connection" : "Open Food Facts is busy")}
      {note(state === "failed" ? "Try again, or add it from the label." : "Try again in a minute, or add it from the label.")}
      <button type="button" className={primary} data-sheet-action="main" onClick={ask(() => online.lookUp("tap"))}>Try again</button>
      {add("Add from the label", secondary)}
    </>}
    {state === "found" && <>
      <span role="status">Found in Open Food Facts</span>
      {found.map(product => <button key={product.code} type="button" className={primary + " flex-col gap-1 [overflow-wrap:anywhere]"} data-sheet-action=""
        onClick={() => onCreate(product)}>
        <span>{[product.name, product.brand].filter(Boolean).join(" · ") || "Unnamed product"}</span>
        <span className="text-xs text-foreground">{found.length > 1 && product.code + " · "}{product.nutrients["1008"] == null
          ? "Calories unknown" : `${labelValue(product.nutrients["1008"])} kcal / 100 ${product.per ?? "g"}`} · Review label →</span>
      </button>)}
      <BarcodeCredit online={found[0].online} />
      {add("Create food with this barcode", secondary)}
    </>}
    {online.unsaved && <p role="alert" className="text-xs">Couldn’t save this setting. Try again in Settings.</p>}
  </div>;
}
