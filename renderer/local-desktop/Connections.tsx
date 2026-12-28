import { useState } from "react";
import { Assistants } from "./Assistants";
import { local } from "./diary";
import { assistantGuide } from "./locations";

/** What else can use this diary, and where each of them is set up. */
export function Connections({ web }: { web?: boolean }) {
  const [failed, setFailed] = useState(false);
  const open = async () => {
    setFailed(false);
    try { await local("openAssistants"); }
    catch { setFailed(true); }
  };
  return <section className="local-connections">
    <h2>
      <svg width="18" height="18" viewBox="0 0 24 24" stroke="currentColor" strokeWidth="1.7"
        fill="none" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d="M10 14a4.5 4.5 0 0 0 6.4 0l3.2-3.2a4.5 4.5 0 0 0-6.4-6.4L12 5.6M14 10a4.5 4.5 0 0 0-6.4 0l-3.2 3.2a4.5 4.5 0 0 0 6.4 6.4L12 18.4"/>
      </svg>Connections
    </h2>
    <dl>
      <div><dt>Apple Health, Health Connect</dt><dd>In the phone app</dd></div>
      {!web && <div>
        <dt>AI assistants</dt>
        <dd><button type="button" aria-label="Set up AI assistants" onClick={() => void open()}>Set up ↗</button></dd>
      </div>}
    </dl>
    {web && <Assistants />}
    {failed && <p role="alert" className="break-all select-text">Couldn’t open GitHub. Copy this link into your browser.<br />{assistantGuide}</p>}
  </section>;
}
