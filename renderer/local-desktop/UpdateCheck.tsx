import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { ModalOverlay } from "@/app/app/diary/ModalOverlay";
import { flushEdits, settled } from "@/lib/unsaved";
import { CopyDetails } from "./CopyDetails";
import { local } from "./diary";
import { latestRelease as latest } from "./locations";
import { Icon, Notice } from "./Notice";
import Link, { usePathname } from "./router";

declare const NUTRITERM_VERSION: string;

type Release = { version: string; newer: boolean; installable?: boolean; everyDevice?: boolean };
// Only a web host reports whether its operator lets browsers install.
type Preferences = { enabled: boolean; due: boolean; installs?: boolean };
type Mode = "automatic" | "manual";
type Installation = "idle" | "installing" | "unsaved" | "failed" | "installed" | "started";
const installed = typeof NUTRITERM_VERSION === "undefined" ? "development" : NUTRITERM_VERSION;

function canInstall(release?: Release): release is Release {
  return release?.newer === true && release.installable === true;
}

// A web update ends this page. web.js leaves the version behind so that the
// next one can tell whether it's running.
function attempted() {
  try {
    const version = sessionStorage.getItem("nutriterm.update") ?? undefined;
    sessionStorage.removeItem("nutriterm.update");
    return version;
  } catch { return undefined; }
}

function useUpdates(opened: boolean) {
  const [automatic, setAutomatic] = useState<boolean>();
  const [saving, setSaving] = useState(false);
  const [settingError, setSettingError] = useState<"" | "read" | "save">("");
  const [checking, setChecking] = useState(false);
  const [failed, setFailed] = useState(false);
  const [release, setRelease] = useState<Release>();
  const [notice, setNotice] = useState(false);
  const [installation, setInstallation] = useState<Installation>("idle");
  const [hostInstalls, setHostInstalls] = useState(false);
  const [finished, setFinished] = useState<string>();
  const busy = useRef(false);

  const check = useCallback(async (mode: Mode) => {
    if (busy.current) return;
    busy.current = true;
    setChecking(true);
    setFailed(false);
    setNotice(false);
    setRelease(undefined);
    setInstallation("idle");
    try {
      // Another tab may have disabled checks or claimed today's check.
      const result = await local<Release | null>("checkUpdates", mode);
      if (result) {
        setRelease(result);
        setNotice(mode === "automatic" && result.newer);
      }
    } catch {
      setFailed(true);
    } finally {
      busy.current = false;
      setChecking(false);
    }
  }, []);

  async function install(fromNotice = false) {
    if (busy.current || saving || !opened || !canInstall(release)) return;
    busy.current = true;
    setNotice(false);
    setInstallation("installing");
    try {
      if (!await flushEdits() || !await settled()) {
        setInstallation("unsaved");
      } else {
        const result = await local<unknown>("installUpdate", release.version);
        if (result === "installed" || result === "started") {
          // The running app still reports the old version. Don't offer
          // the same update again while an installer may be running.
          setInstallation(result);
          setNotice(fromNotice && result === "installed");
          return;
        }
        setInstallation("failed");
      }
    } catch {
      setInstallation("failed");
    }
    setNotice(fromNotice);
    busy.current = false;
  }

  useEffect(() => {
    if (!opened) return;
    let active = true;
    if (window.nutritermWeb) setFinished(attempted());
    // Only read local preferences after the diary opens. The host checks
    // consent and the daily limit again immediately before requesting data.
    local<Preferences>("updateStatus").then(({ enabled, due, installs }) => {
      if (!active) return;
      setAutomatic(enabled);
      setHostInstalls(installs === true);
      if (enabled && due) void check("automatic");
    }).catch(() => { if (active) setSettingError("read"); });
    return () => { active = false; };
  }, [opened, check]);

  // A different tab may have changed the host preference while we were away.
  useEffect(() => {
    if (!opened || saving || !window.nutritermWeb) return;
    let active = true;
    const refresh = () => {
      local<Preferences>("updateStatus").then(({ enabled }) => {
        if (active) {
          setAutomatic(enabled);
          setSettingError("");
        }
      }).catch(() => { if (active) setSettingError("read"); });
    };
    window.addEventListener("focus", refresh);
    return () => { active = false; window.removeEventListener("focus", refresh); };
  }, [opened, saving]);

  async function toggle(enabled: boolean) {
    setSaving(true);
    try {
      setAutomatic(await local<boolean>("setUpdateChecks", enabled));
      setSettingError("");
    } catch {
      setSettingError("save");
    } finally {
      setSaving(false);
    }
  }

  return { automatic, saving, settingError, checking, failed, release, notice, setNotice, check, toggle, installation, install,
    hostInstalls, finished, setFinished };
}

const Updates = createContext<ReturnType<typeof useUpdates> | null>(null);
const icons = {
  update: "M3 11a9 9 0 0 1 15.5-5L21 9m0-6v6h-6m6 4a9 9 0 0 1-15.5 5L3 15m0 6v-6h6",
  download: "M12 4v11m-4-4 4 4 4-4M4 15v5h16v-5",
  release: "M7 17 17 7M9 7h8v8",
  settings: "M3 6h10m4 0h4M3 12h3m4 0h11M3 18h10m4 0h4M17 6a2 2 0 1 1-4 0 2 2 0 1 1 4 0M10 12a2 2 0 1 1-4 0 2 2 0 1 1 4 0M17 18a2 2 0 1 1-4 0 2 2 0 1 1 4 0",
};

/** The release page, and where to find it when no browser opens. */
function useReleases(web = false, disabled = false) {
  const [failed, setFailed] = useState(false);
  const [pending, setPending] = useState(false);
  async function open() {
    setPending(true);
    setFailed(false);
    try { await local("openReleases"); }
    catch { setFailed(true); }
    finally { setPending(false); }
  }
  const label = <><Icon d={icons.release} />View release</>;
  return {
    failed,
    help: <span className="break-all select-text">Couldn’t open the release. Visit {latest}</span>,
    link: (kind = "") => web
      ? <a className={"update-button " + kind} href={latest} target="_blank" rel="noreferrer noopener">{label}</a>
      : <button className={"update-button " + kind} type="button" disabled={pending || disabled} onClick={open}>{label}</button>,
  };
}

/** Floats over a page until it's answered or closed. */
function UpdateNotice({ text, bad, close, onClose, settings, children }: {
  text: ReactNode; bad?: boolean; close: string; onClose: () => void; settings: boolean; children?: ReactNode;
}) {
  return <div className="update-notice" role="status">
    <div className="update-title">
      <Icon d={icons.download} size={18} /><h2>Nutriterm Update</h2>
      <button type="button" onClick={onClose} aria-label={close}><Icon d="m6 6 12 12M18 6 6 18" /></button>
    </div>
    <Notice bad={bad}>{text}</Notice>
    <div className="update-actions">
      {!settings && <Link className="update-button quiet" href="/app/settings"><Icon d={icons.settings} />Settings</Link>}
      {children ?? <button type="button" className="update-button" onClick={onClose}>Close</button>}
    </div>
  </div>;
}

export function UpdatesProvider({ opened, children }: { opened: boolean; children: ReactNode }) {
  const updates = useUpdates(opened);
  const settings = usePathname() === "/app/settings";
  const { notice, setNotice, release, installation, finished, setFinished } = updates;
  const web = window.nutritermWeb;
  const releases = useReleases(web);
  const version = release?.version;
  useEffect(() => { if (settings && notice) setNotice(false); }, [settings, notice, setNotice]);
  return <Updates.Provider value={updates}>
    {children}
    {(installation === "installing" || installation === "started") && <ModalOverlay labelledBy="update-title" className="update-modal" bare>
      <div className="update-title"><Icon d={icons.download} size={18} /><h2 id="update-title">Installing Update</h2></div>
      <div role="status"><Notice>{installation === "started"
        ? "Nutriterm will close to finish installing. It opens again when it’s done."
        : web ? `Installing ${version}. Your host will back up and restart. Have your browser key ready.`
        : `Downloading and verifying ${version}. Keep Nutriterm open.`}</Notice></div>
      <progress aria-labelledby="update-title" />
    </ModalOverlay>}
    {finished && <UpdateNotice settings={settings} close="Dismiss update result" onClose={() => setFinished(undefined)}
      bad={finished !== installed} text={finished === installed ? `Web host updated to ${installed}.`
        : `Update incomplete. The web host is still on ${installed}. Your server’s log says why.`} />}
    {!settings && !finished && notice && release && <UpdateNotice settings={false} close="Dismiss update notice"
      onClose={() => setNotice(false)} bad={releases.failed || installation === "unsaved" || installation === "failed"}
      text={releases.failed ? releases.help
        : installation === "installed" ? `Installed ${version}. Reopen Nutriterm to finish.`
        : installation === "unsaved" ? "Check your unsaved changes before installing."
        : installation === "failed" ? `Couldn’t install ${version}. Try again from Settings.`
        : `Nutriterm ${version} is available.`}>
      {installation !== "idle" ? undefined : canInstall(release) && !release.everyDevice
        ? <button className="update-button primary" type="button" disabled={updates.saving}
          title="Download and install this update. Your system may ask for approval."
          onClick={() => void updates.install(true)}><Icon d={icons.download} />Install now</button>
        : releases.link()}
    </UpdateNotice>}
  </Updates.Provider>;
}

export function UpdateCheck({ web }: { web?: boolean }) {
  const { automatic, saving, settingError, checking, failed, release, check, toggle, installation, install, hostInstalls } = useContext(Updates)!;
  const installing = installation === "installing";
  const complete = installation === "installed" || installation === "started";
  const releases = useReleases(web, installing);
  const ready = !complete && canInstall(release);
  const operator = web && !hostInstalls && automatic !== undefined ? "Your server operator installs updates." : "";
  const status = checking ? "Checking GitHub…"
    : failed ? "Couldn’t reach GitHub. Try again later."
    : !release ? operator
    : installation === "installed" ? `Installed ${release.version}. Reopen Nutriterm to finish.`
    : ready && release.everyDevice ? `Update all your devices to ${release.version}. Sync pauses until they match.`
    : release.newer ? `Nutriterm ${release.version} is available${web ? " for this host" : ""}.${operator && " " + operator}`
    : release.version === installed ? "You’re up to date."
    : `Installed version is newer than the latest release (${release.version}).`;
  const problem = installation === "unsaved" ? "Changes didn’t save. Review them before updating."
    : installation === "failed" ? "Installation failed. Try again or open the release." : "";
  return <section id="local-update-check">
    <h2><Icon d={icons.update} size={18} />Updates <span className="update-version">v{installed}</span></h2>
    <label className="update-row">
      <span id="update-launch">Check on launch</span>
      <small id="update-privacy">{web ? "After unlock, checks" : "Checks"} GitHub at most once a day. No diary data is sent.</small>
      <input type="checkbox" role="switch" checked={automatic ?? false} aria-labelledby="update-launch" aria-describedby="update-privacy"
        disabled={installing || saving || (automatic === undefined && !settingError)}
        onChange={event => void toggle(event.target.checked)} />
    </label>
    {settingError && <Notice bad role="alert">{`Couldn’t ${settingError} your update preference.`}</Notice>}
    <div role="status" id="update-state">{status && !problem && <Notice bad={failed}>{status}</Notice>}</div>
    {problem && <Notice bad role="alert">{problem}</Notice>}
    {releases.failed && <Notice bad role="alert">{releases.help}</Notice>}
    {ready && <div className="update-row">
      <span id="install-hint">{web ? "Server backs up and restarts" : "Nutriterm may close"}
        <small>{web ? "Have your browser key ready." : "Your system may ask for approval."}</small></span>
      <button type="button" className="update-button primary" aria-describedby={"install-hint" + (release.everyDevice ? " update-state" : "")}
        disabled={saving || installing} onClick={() => void install()}><Icon d={icons.download} />Download and install</button>
    </div>}
    <div className="update-actions">
      <button type="button" className="update-button" disabled={checking || saving || installing || complete}
        onClick={() => void check("manual")}><Icon d={icons.update} />{checking ? "Checking…" : "Check for updates"}</button>
      {releases.link("link")}
    </div>
    <CopyDetails version={installed} web={web} />
  </section>;
}
