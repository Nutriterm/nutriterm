/** Calendar date in the browser's time zone, without a conversion to UTC. */
export function localIsoDate(d: Date): string {
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

/**
 * Step a YYYY-MM-DD date by `days` (positive = forward, negative = back),
 * returning a YYYY-MM-DD string. Civil-day arithmetic that survives DST
 * transitions because UTC midnight is a single global instant.
 *
 * Use this whenever you need to walk dates relative to a known YYYY-MM-DD
 * — `new Date(getTime() ± 86_400_000)` is wrong at DST boundaries since
 * spring-forward day is only 23h wall-clock.
 *
 * Lives in its own file (vs `today.ts`) so client components can import
 * it without dragging in `next/headers` — that import only works in
 * Server Components and crashes the production Turbopack build when
 * pulled into a client bundle.
 */
export function shiftIsoDate(iso: string, days: number): string {
  const d = new Date(iso + "T00:00:00Z");
  d.setUTCDate(d.getUTCDate() + days);
  return d.toISOString().slice(0, 10);
}
