import { useSyncExternalStore } from "react";

// The width where every page takes on its phone layout. The style sheets use
// the same one.
const query = "(max-width: 760px)";

function subscribe(changed: () => void) {
  const media = window.matchMedia?.(query);
  media?.addEventListener?.("change", changed);
  return () => media?.removeEventListener?.("change", changed);
}

/** On a phone, a field that takes the focus by itself brings up the keyboard,
 *  over what the person came to see. */
export const touchOnly = () => window.matchMedia?.(query + " and (hover: none)")?.matches ?? false;

/** For what a phone has and a computer doesn't. Style sheets do the rest. */
export function usePhone() {
  return useSyncExternalStore(subscribe, () => window.matchMedia?.(query)?.matches ?? false, () => false);
}
