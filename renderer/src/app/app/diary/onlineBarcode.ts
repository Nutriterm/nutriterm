import { useCallback, useEffect, useRef, useState } from "react";
import { local } from "../../../../local-desktop/diary";
import { barcodeCandidates } from "./Barcode";
import type { BarcodeProduct } from "./BarcodeLibrary";

// Eight of the digits still being typed can be a barcode too.
const typing = 700;

// The host keeps this switch. Another tab or window may have changed it.
export function useAlwaysOnline() {
  const [always, setAlways] = useState<boolean>();
  const [failed, setFailed] = useState(false);
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    let active = true;
    const read = () => {
      local<{ always: boolean }>("barcodeOnlineStatus").then(status => {
        if (!active) return;
        setAlways(status.always === true);
        setFailed(false);
      }).catch(() => { if (active) setFailed(true); });
    };
    read();
    window.addEventListener("focus", read);
    return () => { active = false; window.removeEventListener("focus", read); };
  }, []);
  async function change(next: boolean) {
    setSaving(true);
    setFailed(false);
    try {
      setAlways(await local<boolean>("barcodeOnlineAlways", next));
      return true;
    } catch {
      setFailed(true);
      return false;
    } finally {
      setSaving(false);
    }
  }
  return { always, setAlways, failed, disabled: saving || (always === undefined && !failed), change };
}

type State = "idle" | "looking" | "missing" | "unlabelled" | "limited" | "failed" | "found";
// `false` when the switch is off on the host.
type Answer = Omit<BarcodeProduct, "code" | "online"> | "limited" | null | false;

// The page names a checked code and the host asks Open Food Facts about it.
// `missed` is true once nothing on the device matches.
export function useOnlineLookup(barcode: string, missed: boolean) {
  const { always, setAlways, failed, change } = useAlwaysOnline();
  const [state, setState] = useState<State>("idle");
  const [unsaved, setUnsaved] = useState(false);
  const [products, setProducts] = useState<BarcodeProduct[]>([]);
  const generation = useRef(0);

  const lookUp = useCallback(async (asked: "tap" | "always") => {
    const current = ++generation.current;
    const found: BarcodeProduct[] = [];
    setState("looking");
    try {
      for (const code of barcodeCandidates(barcode)) {
        const answer = await local<Answer>("barcodeOnlineLookup", code, asked);
        if (current !== generation.current) return;
        if (answer === false) {
          setAlways(false);
          return setState("idle");
        }
        if (answer === "limited") {
          if (!found.length) return setState("limited");
          break;
        }
        if (answer) found.push({ ...answer, code, online: true });
      }
    } catch {
      if (current !== generation.current) return;
      if (!found.length) return setState("failed");
    }
    const labels = found.filter(product => Object.keys(product.nutrients).length);
    setProducts(labels.length ? labels : found.slice(0, 1));
    setState(labels.length ? "found" : found.length ? "unlabelled" : "missing");
  }, [barcode, setAlways]);

  // The answer is wanted now, also when the switch can't be saved.
  async function lookUpAlways() {
    const current = ++generation.current;
    setState("looking");
    const saved = await change(true);
    if (current !== generation.current) return;
    setUnsaved(!saved);
    await lookUp("tap");
  }

  const automatic = missed && always === true && state === "idle";
  useEffect(() => {
    if (!automatic) return;
    const timer = setTimeout(() => void lookUp("always"), typing);
    return () => clearTimeout(timer);
  }, [automatic, lookUp]);
  useEffect(() => () => { generation.current++; }, []);

  // Neither a question nor an answer before the switch is known.
  const known = always !== undefined || failed;
  return { always, state: !known ? "checking" : automatic ? "looking" : state, products, lookUp, lookUpAlways, unsaved } as const;
}
