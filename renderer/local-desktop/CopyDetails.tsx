import { useRef, useState } from "react";
import { flushSync } from "react-dom";
import { resolveTheme, themes } from "@/app/app/appearance/options";
import { local } from "./diary";
import { Icon, Notice } from "./Notice";

type Host = { build: string; system: string; sync: boolean | null };

/** Each line is named here, so a new field on the host never reaches a report. */
export function report(version: string, web: boolean, host: Host) {
  const theme = resolveTheme(document.querySelector<HTMLElement>("[data-theme]")?.dataset.theme);
  return [
    `Nutriterm ${version} · ${web ? "web" : "desktop"}`,
    `Build: ${host.build}`,
    `${web ? "Server" : "System"}: ${host.system}`,
    `Browser: ${navigator.userAgent}`,
    `Screen: ${screen.width} × ${screen.height}, window ${innerWidth} × ${innerHeight}, scale ${Math.round(devicePixelRatio * 100) / 100}`,
    `Theme: ${theme ? themes[theme] : "unknown"}`,
    `Sync: ${host.sync === null ? "unknown" : host.sync ? "set up" : "not set up"}`,
  ].join("\n");
}

export function CopyDetails({ version, web = false }: { version: string; web?: boolean }) {
  const [text, setText] = useState("");
  const [copied, setCopied] = useState(false);
  const [problem, setProblem] = useState("");
  const shown = useRef<HTMLPreElement>(null);
  async function copy() {
    setCopied(false);
    setProblem("");
    try {
      const details = report(version, web, await local<Host>("details"));
      flushSync(() => setText(details));
      try {
        await navigator.clipboard.writeText(details);
      } catch {
        // Plain HTTP has no clipboard API. Copy the text on the page instead.
        getSelection()?.selectAllChildren(shown.current!);
        if (!document.execCommand("copy")) return setProblem("Select and copy the text.");
      }
      setCopied(true);
    } catch {
      setProblem("Couldn’t read version details.");
    }
  }
  return <>
    <div className="update-row">
      <span>Version details</span>
      <button type="button" className="update-button quiet" onClick={() => void copy()}>
        <Icon d={copied ? "m5 12.5 4.5 4.5L19 7" : "M9 9h11v11H9zM15 9V4H4v11h5"} />{copied ? "Copied" : "Copy details"}
      </button>
    </div>
    <div role="status">
      {copied && <span className="sr-only">Version details copied.</span>}
      {problem && <Notice bad>{problem}</Notice>}
    </div>
    {text && <pre ref={shown} className="copied-details">{text}</pre>}
  </>;
}
