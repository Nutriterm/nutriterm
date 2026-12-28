// Stands in for Recharts, a third of all the code here, which only Profile's
// charts use. It is fetched once the first page is drawn. See build.cjs.
import * as react from "react";
import * as dom from "react-dom";
import * as jsx from "react/jsx-runtime";
import type * as Recharts from "recharts";

declare global {
  interface Window {
    nutritermReact: Record<string, unknown>;
    nutritermCharts?: typeof Recharts;
  }
}

export let CartesianGrid: typeof Recharts.CartesianGrid;
export let Line: typeof Recharts.Line;
export let LineChart: typeof Recharts.LineChart;
export let ReferenceDot: typeof Recharts.ReferenceDot;
export let ResponsiveContainer: typeof Recharts.ResponsiveContainer;
export let Tooltip: typeof Recharts.Tooltip;
export let XAxis: typeof Recharts.XAxis;
export let YAxis: typeof Recharts.YAxis;

// Both scripts have to draw with the same React.
window.nutritermReact = { react, "react-dom": dom, "react/jsx-runtime": jsx };
const here = (document.currentScript as HTMLScriptElement).src;

let loading: Promise<void> | undefined;

// Asked twice, it is still one fetch. One that failed is made again.
export function loadCharts() {
  return loading ??= load().catch(error => {
    loading = undefined;
    throw error;
  });
}

async function load() {
  await new Promise((resolve, reject) => {
    const script = document.createElement("script");
    script.src = new URL("charts.js", here).href;
    script.onload = resolve;
    script.onerror = reject;
    document.head.append(script);
  });
  ({ CartesianGrid, Line, LineChart, ReferenceDot, ResponsiveContainer, Tooltip, XAxis, YAxis } = window.nutritermCharts!);
}
