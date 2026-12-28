import { useEffect, useRef, useState } from "react";
import { BarcodeCredit } from "@/app/app/diary/BarcodeLibrary";
import { useAlwaysOnline } from "@/app/app/diary/onlineBarcode";
import { local } from "./diary";

type Library = {
  state: "missing" | "ready" | "downloading" | "error" | "disabled" | "unavailable";
  bytes?: number;
  cancelling?: boolean;
};
const totalBytes = 111_624_192;

/** The optional library that finds packaged foods offline. The download
 *  belongs to the host and goes on when Settings closes. */
function MoreBarcodes({ web }: { web?: boolean }) {
  const [library, setLibrary] = useState<Library>();
  const [review, setReview] = useState(false);
  const [pending, setPending] = useState(false);
  const update = useRef<(action: string) => Promise<void>>(async () => {});
  const panel = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let generation = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    async function request(action: string) {
      const current = ++generation;
      clearTimeout(timer);
      if (action !== "barcodeStatus") setPending(true);
      try {
        const next = await local<Library>(action);
        if (current !== generation) return;
        setLibrary(next);
        if (next.state === "downloading") timer = setTimeout(() => void request("barcodeStatus"), 750);
      } catch {
        if (current === generation) setLibrary({ state: "unavailable" });
      } finally {
        if (current === generation) setPending(false);
      }
    }
    update.current = request;
    void request("barcodeStatus");
    return () => { generation++; clearTimeout(timer); };
  }, []);

  // The button that was pressed may be gone.
  const act = (action?: string, open = true) => {
    panel.current?.focus({ preventScroll: true });
    setReview(open);
    if (action) void update.current(action);
  };
  if (!library) return null;
  const { state } = library;
  const percent = Math.min(100, Math.floor((library.bytes ?? 0) * 100 / totalBytes));
  return <div ref={panel} tabIndex={-1} className="local-library">
    {state === "ready" ? <>
      <p role="status">520,432 packaged foods are ready to use offline.</p>
      <BarcodeCredit />
    </> : state === "downloading" ? <>
      <p role="status">{library.cancelling ? "Cancelling…"
        : percent === 100 ? "Verifying library…" : `Downloading barcodes · ${percent}%`}</p>
      <progress max={totalBytes} value={library.bytes} aria-label="Barcode download" />
      <button type="button" disabled={pending || library.cancelling} onClick={() => act("barcodeCancel", false)}>
        Cancel download
      </button>
    </> : !review ? <button type="button" onClick={() => act()}>
      Get more barcodes <span aria-hidden="true">↓</span>
    </button> : <>
      <h3>Get more barcodes</h3>
      {state === "disabled" ? <>
        <p>Downloads are off on this web host. To turn them on, see “Extra Barcodes In Web” in the self-hosting guide.</p>
        <code>NUTRITERM_WEB_BARCODE_DOWNLOADS=1</code>
      </> : state === "unavailable" ? <>
        <p role="alert">Couldn’t check the extra library.</p>
        <button type="button" disabled={pending} onClick={() => act("barcodeStatus")}>Check again</button>
      </> : <>
        <p>520,432 packaged foods, found offline by barcode or name. {web ? "Your web host" : "This computer"} downloads
          the full file from GitHub. No barcode or diary data goes to GitHub.</p>
        <BarcodeCredit />
        {state === "error" && <p role="alert">Couldn’t download or verify the library. Check the connection and free space.</p>}
        <button type="button" className="update-install" disabled={pending} onClick={() => act("barcodeDownload")}>
          Download · 112 MB <span aria-hidden="true">↓</span>
        </button>
      </>}
      <button type="button" disabled={pending} onClick={() => act(undefined, false)}>
        {state === "disabled" ? "Close" : "Not now"}
      </button>
    </>}
  </div>;
}

export function BarcodeLookup({ web }: { web?: boolean }) {
  const { always, disabled, failed, change } = useAlwaysOnline();
  return <section id="local-barcodes">
    <h2>
      <svg width="18" height="18" viewBox="0 0 24 24" stroke="currentColor" strokeWidth="1.7"
        fill="none" strokeLinecap="round" aria-hidden="true">
        <path d="M3 5v14M7 5v14M11 5v14M14 5v14M18 5v14M21 5v14"/>
      </svg>Barcodes
    </h2>
    <label className="update-toggle">
      <input type="checkbox" checked={always ?? false} disabled={disabled} aria-describedby="barcode-privacy"
        onChange={event => void change(event.target.checked)} />
      Always look up barcodes online
    </label>
    <p id="barcode-privacy">{web ? "This host sends" : "Sends"} only the barcode to Open Food Facts.</p>
    {failed && <p role="alert">Couldn’t access this setting. Try again.</p>}
    <MoreBarcodes web={web} />
  </section>;
}
