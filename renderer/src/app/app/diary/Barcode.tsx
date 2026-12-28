"use client";

import { useEffect, useRef, useState } from "react";
import { usePhone } from "../usePhone";
import { DiaryIcon } from "./DiaryIcon";

// Like the Rust index, preserve leading zeroes and compare GTINs as strings.
function canonicalGtin(value: string): string | null {
  if (!/^(?:\d{8}|\d{12,14})$/.test(value) || /^0+$/.test(value)) return null;
  const sum = [...value].reverse().reduce((total, d, i) => total + Number(d) * (i % 2 ? 3 : 1), 0);
  return sum % 10 === 0 ? value.padStart(14, "0") : null;
}

function expandUpce(raw: string): string | null {
  if (!/^[01]\d{7}$/.test(raw)) return null;
  const [n,a,b,c,d,e,f,check] = raw;
  const body = f <= "2" ? a+b+f+"0000"+c+d+e
    : f === "3" ? a+b+c+"00000"+d+e
    : f === "4" ? a+b+c+d+"00000"+e
    : a+b+c+d+e+"0000"+f;
  const code = n+body+check;
  return canonicalGtin(code) ? code : null;
}

// A new label defaults to UPC-E. Send the original digits to search so
// the Rust index can also match an EAN-8 with the same printed digits.
export function gtin(raw: string): string | null {
  if (raw.length > 48) return null;
  const value = raw.trim().replace(/[ -]/g, "");
  return canonicalGtin(expandUpce(value) ?? value);
}

// Typed digits can be valid as both UPC-E and EAN-8. Scanned ambiguous
// codes have already been disambiguated by scanValue.
export function barcodeCandidates(raw: string): string[] {
  const preferred = gtin(raw);
  if (!preferred) return [];
  const literal = canonicalGtin(raw.trim().replace(/[ -]/g, ""));
  return literal && literal !== preferred ? [preferred, literal] : [preferred];
}

export function scanValue({rawValue: raw, format}: {rawValue: string; format?: string}): string | null {
  if (format === "upc_e") return expandUpce(raw);
  if (format === "ean_8") {
    // Preserve the scanner's reading when the code also passes as UPC-E.
    if (!/^\d{8}$/.test(raw) || !canonicalGtin(raw)) return null;
    return expandUpce(raw) ? raw.padStart(14, "0") : raw;
  }
  return gtin(raw) ? raw : null;
}

type Detector = new (options: {formats: string[]}) => {
  detect(source: HTMLVideoElement): Promise<{rawValue: string; format?: string}[]>;
};

function cameraDetector() {
  return (globalThis as typeof globalThis & { BarcodeDetector?: Detector }).BarcodeDetector;
}

export function canScan() {
  return !!cameraDetector() && !!globalThis.navigator?.mediaDevices?.getUserMedia;
}

export function BarcodeScan({ onCode }: {onCode: (value: string) => void}) {
  const phone = usePhone();
  const [active, setActive] = useState(false);
  const [error, setError] = useState<"" | "refused" | "failed">("");
  const video = useRef<HTMLVideoElement>(null);
  const accept = useRef(onCode);
  useEffect(() => { accept.current = onCode; }, [onCode]);
  useEffect(() => {
    if (!active) return;
    const element = video.current;
    const Detector = cameraDetector();
    if (!element || !Detector) return;
    let disposed = false;
    let stream: MediaStream | undefined;
    let next: ReturnType<typeof setTimeout>;
    function stop() {
      clearTimeout(next);
      stream?.getTracks().forEach(track => track.stop());
      stream = undefined;
      if (element) element.srcObject = null;
    }
    function fail(reason?: Error) {
      if (disposed) return;
      stop();
      setActive(false);
      setError(reason?.name === "NotAllowedError" ? "refused" : "failed");
    }
    async function start() {
      if (!Detector || !element) return;
      const detector = new Detector({formats: ["ean_8", "ean_13", "upc_a", "upc_e", "itf"]});
      stream = await navigator.mediaDevices.getUserMedia({video: {facingMode: {ideal: "environment"}}, audio: false});
      if (disposed) return stop();
      element.srcObject = stream;
      await element.play();
      const frame = async () => {
        if (disposed || !stream) return;
        if (element.readyState >= 2) {
          const hits = await detector.detect(element);
          if (disposed || !stream) return;
          const code = hits.map(scanValue).find(Boolean);
          if (code) {
            stop();
            setActive(false);
            accept.current(code);
            return;
          }
        }
        next = setTimeout(() => { void frame().catch(fail); }, 150);
      };
      await frame();
    }
    void start().catch(fail);
    function hide() { if (document.hidden) { stop(); setActive(false); } }
    document.addEventListener("visibilitychange", hide);
    return () => {
      disposed = true;
      document.removeEventListener("visibilitychange", hide);
      stop();
    };
  }, [active]);
  if (!canScan()) return null;
  return <>
    <button type="button" aria-expanded={active} data-sheet-action="" onClick={() => {setError(""); setActive(!active);}}
      className="rounded-md border border-border px-2.5 py-1 text-xs text-accent hover:bg-accent/10">
      {phone && !active && <DiaryIcon name="barcode" size={20} />}
      {active ? "Stop camera" : phone ? "Scan with camera" : "Scan barcode"}
    </button>
    {active && <div className="w-full mt-2">
      <video ref={video} playsInline muted className="w-full max-h-48 rounded-md bg-black" />
      <p role="status" className="mt-1 text-xs text-text-dim">Center the barcode in the frame. Video stays on this device.</p>
    </div>}
    {error && <p role="status" className="w-full text-xs text-text-dim">
      {!phone ? "Camera unavailable. Type the digits or use a USB scanner in Search."
        : error === "refused" ? "Camera access is off. Allow it in your browser’s settings, or type the number."
          : "Camera unavailable. Type the package number instead."}
    </p>}
  </>;
}
