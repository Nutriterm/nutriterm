// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { BarcodeScan, gtin, scanValue } from "@/app/app/diary/Barcode";
import { useUnsaved } from "@/lib/unsaved";
import { UpdateCheck, UpdatesProvider } from "./UpdateCheck";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  delete window.__TAURI__;
});

it("checks package codes before accepting a scan", () => {
  expect(gtin("0 36000-29145 2")).toBe("00036000291452");
  expect(gtin("96385074")).toBe("00000096385074");
  expect(scanValue({format:"upc_e",rawValue:"04963406"})).toBe("049000006346");
  expect(scanValue({format:"upc_e",rawValue:"04963405"})).toBeNull();
  expect(scanValue({format:"ean_8",rawValue:"96385074"})).toBe("96385074");
  expect(gtin("4006381333931")).toBe("04006381333931");
  expect(gtin("10012345000017")).toBe("10012345000017");
  for (const bad of ["00000000","036000291453","food","123","0360002914520"]) expect(gtin(bad)).toBeNull();
});

it("accepts typed UPC-E and respects the scanner's symbology for ambiguous digits", () => {
  for (const [printed, expanded] of Object.entries({
    "04252614": "042100005264", "01234523": "012200003453",
    "01234531": "012300000451", "01234543": "012340000053",
    "01234558": "012345000058", "1 123459 3": "112345000093", "04963406": "049000006346",
  })) expect(gtin(printed)).toBe("00" + expanded);
  expect(gtin("04963407")).toBeNull();
  expect(gtin("00000001234558")).toBe("00000001234558");
  expect(scanValue({format:"upc_e", rawValue:"01234558"})).toBe("012345000058");
  expect(scanValue({format:"ean_8", rawValue:"01234558"})).toBe("00000001234558");
  expect(scanValue({format:"ean_8", rawValue:"04963406"})).toBeNull();
  expect(scanValue({rawValue:"01234558"})).toBe("01234558");
});

function camera(acquire: () => Promise<unknown>) {
  vi.stubGlobal("navigator", {mediaDevices: { getUserMedia: acquire }});
  vi.stubGlobal("BarcodeDetector", class {
    async detect() { return [{rawValue:"1234"}, {rawValue:"036000291452"}]; }
  });
  vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue();
  vi.spyOn(HTMLMediaElement.prototype, "readyState", "get").mockReturnValue(3);
}

it("requests video only after a click, stops the stream and selects one valid code", async () => {
  const stop = vi.fn(), onCode = vi.fn();
  const acquire = vi.fn(async () => ({getTracks: () => [{stop}]}));
  camera(acquire);
  render(<BarcodeScan onCode={onCode}/>);
  expect(acquire).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Scan barcode"));
  await waitFor(() => expect(onCode).toHaveBeenCalledWith("036000291452"));
  expect(stop).toHaveBeenCalledOnce();
  expect(onCode).toHaveBeenCalledOnce();
});

it("releases a camera granted after the picker closed", async () => {
  let grant!: (stream: unknown) => void;
  const stop = vi.fn(), onCode = vi.fn();
  camera(() => new Promise(resolve => { grant = resolve; }));
  const view = render(<BarcodeScan onCode={onCode}/>);
  fireEvent.click(screen.getByText("Scan barcode"));
  view.unmount();
  grant({getTracks: () => [{stop}]});
  await waitFor(() => expect(stop).toHaveBeenCalledOnce());
  expect(onCode).not.toHaveBeenCalled();
});

it("says on a phone that the camera was refused, and can be asked again", async () => {
  const acquire = vi.fn(async () => { throw new DOMException("", "NotAllowedError"); });
  camera(acquire);
  const view = render(<BarcodeScan onCode={vi.fn()}/>);
  fireEvent.click(screen.getByText("Scan barcode"));
  await screen.findByText("Camera unavailable. Type the digits or use a USB scanner in Search.");
  view.unmount();
  vi.stubGlobal("matchMedia", () => ({matches: true}));
  render(<BarcodeScan onCode={vi.fn()}/>);
  fireEvent.click(screen.getByRole("button", {name:"Scan with camera"}));
  await screen.findByText("Camera access is off. Allow it in your browser’s settings, or type the number.");
  acquire.mockRejectedValue(new DOMException("", "NotFoundError"));
  fireEvent.click(screen.getByRole("button", {name:"Scan with camera"}));
  await screen.findByText("Camera unavailable. Type the package number instead.");
  expect(acquire).toHaveBeenCalledTimes(3);
});

function updates(opened = true, web = false) {
  return <UpdatesProvider opened={opened}><UpdateCheck web={web} /></UpdatesProvider>;
}

it("checks only on request by default and opens the release separately", async () => {
  const invoke = vi.fn().mockResolvedValueOnce({enabled:false, due:false})
    .mockResolvedValueOnce({version:"2.1.0", newer:true})
    .mockRejectedValueOnce(new Error("no browser"));
  window.__TAURI__ = {core: {invoke}};
  const view = render(updates(false));
  expect(invoke).not.toHaveBeenCalled();
  view.rerender(updates());
  const toggle = screen.getByRole<HTMLInputElement>("switch", {name:"Check on launch"});
  await waitFor(() => expect(toggle.disabled).toBe(false));
  expect(toggle.checked).toBe(false);
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(invoke).toHaveBeenCalledWith("local", {method:"updateStatus", args:[]});
  fireEvent.click(screen.getByText(/Check for updates/));
  await screen.findByText("Nutriterm 2.1.0 is available.");
  expect(screen.queryByRole("button", {name:"Download and install"})).toBeNull();
  expect(invoke).toHaveBeenLastCalledWith("local", {method:"checkUpdates", args:["manual"]});
  fireEvent.click(screen.getByText(/View release/));
  expect(invoke).toHaveBeenCalledWith("local", {method:"openReleases", args:[]});
  expect((await screen.findByRole("alert")).textContent).toContain("releases/latest");
  view.rerender(updates(true, true));
  expect(screen.getByRole("link").getAttribute("href")).toBe("https://github.com/Nutriterm/nutriterm/releases/latest");
});

it("remembers consent only after a successful save and waits for a new launch", async () => {
  const invoke = vi.fn().mockResolvedValueOnce({enabled:false, due:false})
    .mockRejectedValueOnce(Error("read-only")).mockResolvedValueOnce(true);
  window.__TAURI__ = {core: {invoke}};
  render(updates());
  const toggle = screen.getByRole<HTMLInputElement>("switch");
  await waitFor(() => expect(toggle.disabled).toBe(false));
  fireEvent.click(toggle);
  expect((await screen.findByRole("alert")).textContent).toBe("Couldn’t save your update preference.");
  expect(toggle.checked).toBe(false);
  fireEvent.click(toggle);
  await waitFor(() => expect(toggle.checked).toBe(true));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(invoke).toHaveBeenLastCalledWith("local", {method:"setUpdateChecks", args:[true]});
  expect(invoke).toHaveBeenCalledTimes(3);
});

it("reports a newer release without opening anything and dismisses the notice", async () => {
  const invoke = vi.fn().mockResolvedValueOnce({enabled:true, due:true})
    .mockResolvedValueOnce({version:"3.2.1", newer:true});
  window.__TAURI__ = {core: {invoke}};
  render(updates());
  const dismiss = await screen.findByLabelText("Dismiss update notice");
  expect(invoke).toHaveBeenCalledTimes(2);
  expect(invoke).toHaveBeenLastCalledWith("local", {method:"checkUpdates", args:["automatic"]});
  fireEvent.click(dismiss);
  expect(screen.queryByLabelText("Dismiss update notice")).toBeNull();
  expect(screen.getByText("Nutriterm 3.2.1 is available.")).toBeDefined();
});

it("skips a recent check and allows manual retries without recommending a downgrade", async () => {
  const invoke = vi.fn().mockResolvedValueOnce({enabled:true, due:false})
    .mockRejectedValueOnce(Error("offline")).mockResolvedValueOnce({version:"0.6.1", newer:false});
  window.__TAURI__ = {core: {invoke}};
  render(updates());
  await waitFor(() => expect(screen.getByRole<HTMLInputElement>("switch").checked).toBe(true));
  expect(invoke).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByText(/Check for updates/));
  await screen.findByText(/Couldn’t reach GitHub/);
  fireEvent.click(screen.getByText(/Check for updates/));
  await screen.findByText("Installed version is newer than the latest release (0.6.1).");
  expect(screen.queryByLabelText("Dismiss update notice")).toBeNull();
});

const installButton = {name:"Download and install"};
const update = {version:"2.1.0", newer:true, installable:true};

it("starts the offered install directly from a launch notice without leaving the diary", async () => {
  const invoke = vi.fn().mockResolvedValueOnce({enabled:true, due:true}).mockResolvedValueOnce(update)
    .mockResolvedValueOnce("installed");
  window.__TAURI__ = {core: {invoke}};
  render(<UpdatesProvider opened><div>Diary</div></UpdatesProvider>);
  const button = await screen.findByRole("button", {name:"Install now"});
  expect(invoke).toHaveBeenCalledTimes(2);
  fireEvent.click(button);
  await screen.findByText("Installed 2.1.0. Reopen Nutriterm to finish.");
  expect(invoke).toHaveBeenLastCalledWith("local", {method:"installUpdate", args:["2.1.0"]});
  expect(screen.queryByRole("button", {name:"Install now"})).toBeNull();
  expect(screen.getByText("Diary")).toBeDefined();
});

it("offers an automatic result but installs only the displayed version after a click", async () => {
  let finish!: (value: string) => void;
  const invoke = vi.fn().mockResolvedValueOnce({enabled:true, due:true}).mockResolvedValueOnce(update)
    .mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  window.__TAURI__ = {core: {invoke}};
  const view = render(updates());
  const install = await screen.findByRole<HTMLButtonElement>("button", installButton);
  expect(invoke).toHaveBeenCalledTimes(2);
  expect(install.getAttribute("aria-describedby")).toBe(screen.getByText(/Nutriterm may close/).id);
  fireEvent.click(install);
  fireEvent.click(install);
  const dialog = await screen.findByRole("dialog", {name:"Installing Update"});
  expect(dialog.textContent).toContain("2.1.0");
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("local", {method:"installUpdate", args:["2.1.0"]}));
  view.rerender(<UpdatesProvider opened><div>Diary</div></UpdatesProvider>);
  expect(screen.getByRole("dialog")).toBe(dialog);
  view.rerender(updates());
  expect(screen.getByRole<HTMLButtonElement>("button", installButton).disabled).toBe(true);
  const check = screen.getByRole<HTMLButtonElement>("button", {name:"Check for updates"});
  expect(check.disabled).toBe(true);
  fireEvent.click(check);
  expect(invoke).toHaveBeenCalledTimes(3);
  finish("installed");
  await screen.findByText("Installed 2.1.0. Reopen Nutriterm to finish.");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.queryByRole("button", installButton)).toBeNull();
  expect(check.disabled).toBe(true);
  expect(invoke).toHaveBeenCalledTimes(3);
});

it("waits for typed edits, preserves the release link on failure and retries on request", async () => {
  const save = vi.fn().mockResolvedValueOnce(false).mockResolvedValue(true);
  renderHook(() => useUnsaved(true, save, () => null));
  const invoke = vi.fn().mockResolvedValueOnce({enabled:false, due:false}).mockResolvedValueOnce(update)
    .mockRejectedValueOnce(new Error("private failure details")).mockResolvedValueOnce("started");
  window.__TAURI__ = {core: {invoke}};
  render(updates());
  fireEvent.click(screen.getByText(/Check for updates/));
  const install = await screen.findByRole("button", installButton);
  fireEvent.click(install);
  await screen.findByText("Changes didn’t save. Review them before updating.");
  expect(invoke).toHaveBeenCalledTimes(2);
  expect(save).toHaveBeenCalledOnce();
  fireEvent.click(install);
  await screen.findByText("Installation failed. Try again or open the release.");
  expect(screen.queryByText(/private failure/)).toBeNull();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole<HTMLButtonElement>("button", {name:/View release/}).disabled).toBe(false);
  fireEvent.click(install);
  // Nothing can be typed while the app closes for Windows Setup.
  const closing = await screen.findByText(/Nutriterm will close to finish installing. It opens again/);
  expect(screen.getByRole("dialog", {name:"Installing Update"}).contains(closing)).toBe(true);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByRole("button", installButton)).toBeNull();
  expect(invoke).toHaveBeenCalledTimes(4);
});

it("never offers installation without a host that allows it, for older releases, or after a failed refresh", async () => {
  const invoke = vi.fn().mockResolvedValueOnce({enabled:false, due:false}).mockResolvedValueOnce(update)
    .mockRejectedValueOnce(Error("offline")).mockResolvedValueOnce({...update, newer:false})
    .mockResolvedValueOnce({...update, installable:false});
  window.__TAURI__ = {core: {invoke}};
  render(updates());
  const check = screen.getByRole("button", {name:"Check for updates"});
  fireEvent.click(check);
  await screen.findByText("Nutriterm 2.1.0 is available.");
  expect(screen.getByRole("button", installButton)).toBeDefined();
  fireEvent.click(check);
  await screen.findByText(/Couldn’t reach GitHub/);
  expect(screen.queryByRole("button", installButton)).toBeNull();
  fireEvent.click(check);
  await screen.findByText(/Installed version is newer/);
  expect(screen.queryByRole("button", installButton)).toBeNull();
  fireEvent.click(check);
  await screen.findByText("Nutriterm 2.1.0 is available.");
  expect(screen.queryByRole("button", installButton)).toBeNull();
});

it("installs on a web host only where its operator allows it", async () => {
  vi.stubGlobal("nutritermWeb", true);
  try {
    // An operator who keeps updates to themselves.
    window.__TAURI__ = {core: {invoke: vi.fn().mockResolvedValueOnce({enabled:false, due:false, installs:false})
      .mockResolvedValueOnce({version:"2.1.0", newer:true})}};
    const view = render(updates(true, true));
    await screen.findByText("Your server operator installs updates.");
    fireEvent.click(screen.getByRole("button", {name:"Check for updates"}));
    await screen.findByText("Nutriterm 2.1.0 is available for this host. Your server operator installs updates.");
    expect(screen.queryByRole("button", installButton)).toBeNull();
    view.unmount();

    const invoke = vi.fn().mockResolvedValueOnce({enabled:false, due:false, installs:true})
      .mockResolvedValueOnce({...update, everyDevice:true}).mockImplementationOnce(() => new Promise(() => {}));
    window.__TAURI__ = {core: {invoke}};
    render(updates(true, true));
    fireEvent.click(screen.getByRole("button", {name:"Check for updates"}));
    const install = await screen.findByRole("button", installButton);
    expect(screen.queryByText(/server operator/)).toBeNull();
    const hint = install.getAttribute("aria-describedby")!.split(" ").map(id => document.getElementById(id)!.textContent).join(" ");
    expect(hint).toMatch(/backs up and restarts.*Update all your devices to 2.1.0. Sync pauses until they match/);
    fireEvent.click(install);
    expect((await screen.findByRole("dialog")).textContent).toMatch(/back up and restart.*browser key/);
    await waitFor(() => expect(invoke).toHaveBeenLastCalledWith("local", {method:"installUpdate", args:["2.1.0"]}));
  } finally { vi.unstubAllGlobals(); }
});

it("says once after a web update whether the new version is running", async () => {
  vi.stubGlobal("nutritermWeb", true);
  try {
    for (const [version, message] of [["development", "Web host updated to development."],
      ["2.1.0", "Update incomplete. The web host is still on development. Your server’s log says why."]] as const) {
      sessionStorage.setItem("nutriterm.update", version);
      window.__TAURI__ = {core: {invoke: vi.fn().mockResolvedValue({enabled:false, due:false, installs:true})}};
      const view = render(updates(true, true));
      await screen.findByText(message);
      expect(sessionStorage.getItem("nutriterm.update")).toBeNull();
      fireEvent.click(screen.getByLabelText("Dismiss update result"));
      expect(screen.queryByText(message)).toBeNull();
      view.unmount();
    }
  } finally { vi.unstubAllGlobals(); }
});

it("mentions other devices only for a release that pauses sync", async () => {
  const invoke = vi.fn().mockResolvedValueOnce({enabled:false, due:false}).mockResolvedValueOnce(update)
    .mockResolvedValueOnce({...update, everyDevice:true});
  window.__TAURI__ = {core: {invoke}};
  render(updates());
  const check = screen.getByRole("button", {name:"Check for updates"});
  fireEvent.click(check);
  await screen.findByText(/Nutriterm may close/);
  expect(screen.queryByText(/all your devices/)).toBeNull();
  fireEvent.click(check);
  await screen.findByText(/Update all your devices to 2.1.0/);
  // The launch notice has no room for that, so it leads to Settings instead.
  window.__TAURI__ = {core: {invoke: vi.fn().mockResolvedValueOnce({enabled:true, due:true})
    .mockResolvedValueOnce({...update, everyDevice:true})}};
  render(<UpdatesProvider opened><div>Diary</div></UpdatesProvider>);
  const settings = await screen.findByRole("link", {name:"Settings"});
  expect(settings.closest(".update-notice")!.textContent).toContain("Nutriterm 2.1.0 is available.");
  expect(settings.getAttribute("href")).toContain("tab=settings");
  expect(screen.queryByRole("button", {name:"Install now"})).toBeNull();
});
