/**
 * Tiny presentation helpers shared between server pages and client
 * components. Everything here is pure and dependency-free so it works
 * inside React Server Components, vitest, and the Workers runtime
 * without polyfills.
 */

const SHORT_MONTHS = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec",
];

/**
 * Render an ISO date string ("YYYY-MM-DD") as the same "%b %-d"
 * format the TUI uses on its Profile page — e.g. "2026-04-22" →
 * "Apr 22". The day is unpadded.
 *
 * Returns the input verbatim when it can't be parsed (so callers
 * never need to guard against `null` from the formatter; bad data
 * passes through visibly rather than crashing the render).
 */
export function formatShortDate(isoDate: string): string {
  const parts = isoDate.split("-");
  if (parts.length !== 3) return isoDate;
  const y = parseInt(parts[0], 10);
  const m = parseInt(parts[1], 10);
  const d = parseInt(parts[2], 10);
  if (!Number.isFinite(y) || !Number.isFinite(m) || !Number.isFinite(d)) {
    return isoDate;
  }
  if (m < 1 || m > 12) return isoDate;
  return `${SHORT_MONTHS[m - 1]} ${d}`;
}
