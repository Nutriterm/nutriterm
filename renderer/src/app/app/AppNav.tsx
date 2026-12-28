"use client";

import styles from "./AppShell.module.css";
import Link, { useLinkStatus } from "next/link";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useSearchParams, usePathname } from "next/navigation";
import { LogoutButton } from "./LogoutButton";
import { desktopHref } from "./installed/links";
import { localDiary } from "./installed/mode";
import { localIsoDate } from "@/lib/iso-date";

const ACTIVE_DATE_KEY = "nutriterm_active_date";

/**
 * App navigation bar that preserves the `date` query param across
 * Diary / Nutrients tab switches.
 *
 * The active date is held in sessionStorage so it also survives a
 * detour through pages that don't carry the param (Profile, Settings,
 * Trends): visit Diary on April 15 → click Profile → URL no longer
 * has the date → click back to Diary → AppNav reads the saved date
 * from sessionStorage and constructs /app/diary?date=2026-04-15.
 * Today is not kept, so a link followed after midnight opens the new day.
 *
 * sessionStorage is per-tab and clears when the tab closes, so a
 * fresh visit to the site still lands on today (no date in URL, no
 * date in storage → diary page falls back to its today() default).
 *
 * The same links form a left rail on desktop and a bottom bar on phones.
 */
export function AppNav() {
  const webShortcuts = localDiary && typeof window !== "undefined" && window.nutritermWeb;
  const searchParams = useSearchParams();
  const pathname = usePathname();
  const urlDate = searchParams.get("date");
  const [storedDate, setStoredDate] = useState<string | null>(null);
  const [installed, setInstalled] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  const [tip, setTip] = useState<{ number: number; x: number; y: number }>();
  function dismiss() {
    window.clearTimeout(timer.current);
    setTip(undefined);
  }
  function hover(event: React.PointerEvent<HTMLAnchorElement>, number: number) {
    dismiss();
    if (event.pointerType === "touch" || event.buttons || window.innerWidth < 761) return;
    const link = event.currentTarget;
    const { clientX, clientY } = event;
    timer.current = window.setTimeout(() => {
      if (!link.matches(":hover") || document.querySelector('dialog[open], [role="dialog"]')) return;
      setTip({
        number, x: clientX + 8,
        y: clientY + 56 < window.innerHeight ? clientY + 16 : clientY - 40,
      });
    }, 1000);
  }
  useEffect(() => {
    if (!localDiary) return;
    window.addEventListener("blur", dismiss);
    window.addEventListener("scroll", dismiss, true);
    window.addEventListener("keydown", dismiss);
    return () => {
      window.clearTimeout(timer.current);
      window.removeEventListener("blur", dismiss);
      window.removeEventListener("scroll", dismiss, true);
      window.removeEventListener("keydown", dismiss);
    };
  }, []);

  // Hydrate the saved date on mount (sessionStorage is client-only).
  useEffect(() => {
    /* eslint-disable react-hooks/set-state-in-effect -- post-mount sessionStorage hydration */
    try { setStoredDate(sessionStorage.getItem(ACTIVE_DATE_KEY)); } catch { /* Storage may be blocked. */ }
    setInstalled(!!window.nutritermDesktopV1);
    /* eslint-enable react-hooks/set-state-in-effect */
  }, []);

  // Sign-in callbacks and ordinary links can land on an unmarked route.
  // Only the installed client needs the data adapter for those links.
  useEffect(() => {
    if (!installed || searchParams.get("desktop") === "1" || location.pathname !== pathname) return;
    const current = pathname + location.search + location.hash;
    const next = desktopHref(current);
    if (next !== current) location.replace(next);
  }, [installed, pathname, searchParams]);

  // Whenever the URL carries a date, treat it as the new active date
  // and persist it. Anywhere else in the app that pushes a new date
  // (CalendarPicker, day-shift arrows, Today button) routes through
  // this effect because they all set ?date= in the URL. We mirror it
  // into local state too so the fallback for date-less routes (e.g.
  // /app/profile) tracks the user's most recent in-session date,
  // not just whatever was in sessionStorage at mount.
  useEffect(() => {
    /* eslint-disable react-hooks/set-state-in-effect -- syncing prop to local state for non-URL routes */
    if (urlDate) {
      const picked = urlDate === localIsoDate(new Date()) ? null : urlDate;
      setStoredDate(picked);
      try {
        if (picked) sessionStorage.setItem(ACTIVE_DATE_KEY, picked);
        else sessionStorage.removeItem(ACTIVE_DATE_KEY);
      } catch { /* Kept by this page alone. */ }
    }
    /* eslint-enable react-hooks/set-state-in-effect */
  }, [urlDate]);

  const date = urlDate ?? storedDate;

  function href(path: string, includeDate = true): string {
    const url = includeDate && date ? `${path}?date=${date}` : path;
    return installed ? desktopHref(url) : url;
  }

  return (
    <>
      <nav aria-label="Nutriterm" className={styles.nav}>
        {routes.map(({ label, path, icon, includeDate }, index) => (
          <Link
            key={path}
            href={href(path, includeDate)}
            onPointerMove={localDiary ? event => hover(event, index + 1) : undefined}
            onPointerLeave={localDiary ? dismiss : undefined}
            onPointerDown={localDiary ? dismiss : undefined}
            aria-keyshortcuts={localDiary && !webShortcuts ? `Control+${index + 1} Meta+${index + 1}` : undefined}
            aria-description={webShortcuts ? `Shortcut G then ${index + 1}` : undefined}
            aria-current={pathname === path ? "page" : undefined}
          >
            <NavIcon icon={localDiary ? desktopIcons[index] ?? icon : icon} />
            {label}
          </Link>
        ))}
      </nav>
      {tip && createPortal(<kbd role="tooltip" className={styles.shortcut} style={{ left: tip.x, top: tip.y }}>
        {webShortcuts ? "G then " : navigator.platform.startsWith("Mac") ? "⌘" : "Ctrl + "}{tip.number}
      </kbd>, document.querySelector("[data-nutriterm]") ?? document.body)}
      <LogoutButton className={styles.logout} />
    </>
  );
}

// A slow connection can leave the route's loading UI unavailable at
// click time. Reuse the icon's space until Next commits the navigation.
function NavIcon({ icon }: { icon: string }) {
  const { pending } = useLinkStatus();
  return (
    <svg aria-hidden="true" viewBox="0 0 24 24" width="16" height="16"
      fill="none" stroke="currentColor" strokeWidth="1.7"
      strokeLinecap="round" strokeLinejoin="round"
      className={pending ? "motion-safe:animate-spin text-accent" : undefined}>
      <path d={pending ? "M12 3a9 9 0 1 1-9 9" : icon} />
    </svg>
  );
}

// The desktop and phone use the same open book and leaf symbols.
const desktopIcons = [
  "M12 6c-3-2.4-6-2.8-10-1.4v14c4-1.4 7-1 10 1.4 3-2.4 6-2.8 10-1.4v-14C18 3.2 15 3.6 12 6Zm0 0v14",
  "M5 17C2 10 8 4 21 3c-.5 11-5 18-13 16M3 21l12-12M10 14h5",
  "M3 3v17h18M6 14l4.5-5 3.5 3 6-7",
  "M16 7a4 4 0 1 1-8 0 4 4 0 0 1 8 0M4.5 21a7.5 6 0 0 1 15 0",
];

const routes = [
  { label: "Diary", path: "/app/diary", includeDate: true,
    icon: "M6 3h13a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1H6V3ZM3 7h5M3 12h5M3 17h5M12 8h5M12 12h4" },
  { label: "Nutrients", path: "/app/nutrients", includeDate: true,
    icon: "M4 6h15M4 10h9M4 14h16M4 18h6" },
  { label: "Trends", path: "/app/trends", includeDate: false,
    icon: "M3 3v17h18M6 14l4-5 4 4 6-7" },
  { label: "Profile", path: "/app/profile", includeDate: false,
    icon: "M16 7a4 4 0 1 1-8 0 4 4 0 1 1 8 0M4 21v-2a5 5 0 0 1 5-5h6a5 5 0 0 1 5 5v2" },
  { label: "Settings", path: "/app/settings", includeDate: false,
    icon: "M3 6h10m4 0h4M3 12h3m4 0h11M3 18h10m4 0h4M17 6a2 2 0 1 1-4 0 2 2 0 1 1 4 0M10 12a2 2 0 1 1-4 0 2 2 0 1 1 4 0M17 18a2 2 0 1 1-4 0 2 2 0 1 1 4 0" },
];
