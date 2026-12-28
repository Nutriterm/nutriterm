// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { BarcodeLibrary, type BarcodeProduct } from "../src/app/app/diary/BarcodeLibrary";
import { CreateFoodModal } from "../src/app/app/diary/CreateFoodModal";
import { BarcodeLookup } from "./BarcodeLookup";

const { bridge, createCustomFood } = vi.hoisted(() => ({ bridge: vi.fn(), createCustomFood: vi.fn() }));
vi.mock("./diary", () => ({ local: bridge }));
vi.mock("../src/app/app/diary/actions", () => ({ createCustomFood }));
vi.mock("../src/app/app/installed/mode", () => ({ localDiary: true }));
vi.mock("next/navigation", () => ({ useRouter: () => ({ refresh: vi.fn() }) }));

const cola = {
  name: "Coca-Cola", brand: "Coca-Cola", per: "ml", serving: 355,
  nutrients: { 1008: 39.4366, 1003: 0, 1005: 10.9859, 1093: 7.04225 },
};
let always: boolean, library: string;
let online: (code: string, asked: string) => unknown;

beforeEach(() => {
  vi.useFakeTimers();
  always = false;
  library = "missing";
  online = () => { throw Error("unexpected online lookup"); };
  createCustomFood.mockReset().mockResolvedValue({ ok: true });
  bridge.mockReset().mockImplementation(async (method: string, ...args: never[]) => {
    if (method === "barcodeStatus") return { state: library, bytes: 0 };
    if (method === "barcodeLookup") return null;
    if (method === "barcodeOnlineStatus") return { always };
    if (method === "barcodeOnlineAlways") return always = args[0];
    if (method === "barcodeOnlineLookup") return online(...args as unknown as [string, string]);
    throw Error(method);
  });
});
afterEach(() => { cleanup(); vi.useRealTimers(); });

const wait = (ms = 0) => act(() => vi.advanceTimersByTimeAsync(ms));
const sent = () => bridge.mock.calls.filter(([method]) => method === "barcodeOnlineLookup").map(([, ...args]) => args);
const button = (name: string | RegExp) => screen.getByRole<HTMLButtonElement>("button", { name });
const tap = (name: string | RegExp) => { fireEvent.click(button(name)); return wait(); };
const status = () => screen.getByRole("status").textContent;

// The search dialog does the same with a code that nothing local matches.
function Missed({ code }: { code: string }) {
  const [label, setLabel] = useState<BarcodeProduct>();
  const [creating, setCreating] = useState(false);
  return creating
    ? <CreateFoodModal date="2031-04-20" meals={["Lunch"]} initialBarcode={label?.code ?? code} label={label} onClose={() => {}} />
    : <BarcodeLibrary barcode={code} onCreate={product => { setLabel(product); setCreating(true); }} />;
}
async function miss(code = "067000104022") {
  const view = render(<Missed code={code} />);
  await wait();
  return view;
}

// Nobody should read that a scan can't find something.
const blameless = () => expect(document.body.textContent)
  .not.toMatch(/not found|no (local )?match|doesn.t have|missing|get more barcodes|where does nutriterm/i);

it("asks before a lookup, sends one barcode for Just this once, then saves the label to review", async () => {
  await miss();
  await wait(60_000);
  expect(sent()).toEqual([]);
  expect(status()).toBe("Look up packages online?");
  screen.getByText("Gets the label from Open Food Facts. Only the barcode is sent.");
  blameless();
  let answer!: (value: unknown) => void;
  online = () => new Promise(resolve => { answer = resolve; });
  await tap("Just this once");
  expect(status()).toBe("Looking up…");
  expect(screen.queryByRole("button")).toBeNull();
  expect(document.querySelector("[aria-busy=true]")).toBe(document.activeElement);
  expect(sent()).toEqual([["00067000104022", "tap"]]);
  answer(cola);
  await wait();
  expect(always).toBe(false);
  expect(status()).toBe("Found in Open Food Facts");
  expect(button(/Review label/).textContent).toContain("39.44 kcal / 100 ml");
  expect(screen.queryByText(/Lethio/)).toBeNull();
  blameless();

  await tap(/Review label/);
  screen.getByRole("heading", { name: "Review food label" });
  screen.getByText(/per 100 ml against the package. 1 ml counts as 1 g/);
  screen.getByText("Nutrients per 100 ml");
  expect(screen.getByLabelText<HTMLInputElement>("Volume (ml)").value).toBe("355");
  // A nutrient the label leaves out stays blank. Zero is a value.
  expect(screen.getByLabelText<HTMLInputElement>("Fat").value).toBe("");
  expect(screen.getByLabelText<HTMLInputElement>("Protein").value).toBe("0");
  await tap(/^Save/);
  expect(createCustomFood).toHaveBeenCalledWith(expect.objectContaining({
    gtin: "00067000104022", nutrients: cola.nutrients, serving_name: "355 ml", serving_weight_g: 355,
  }));
});

it("saves the switch and looks this barcode up at once, then never asks again", async () => {
  online = () => cola;
  const view = await miss();
  await tap("Always look up online");
  expect(always).toBe(true);
  expect(sent()).toEqual([["00067000104022", "tap"]]);
  expect(status()).toBe("Found in Open Food Facts");
  await wait(60_000);
  expect(sent().length).toBe(1);
  view.unmount();
  const next = await miss("036000291452");
  expect(status()).toBe("Looking up…");
  await wait(1000);
  expect(sent()[1]).toEqual(["00036000291452", "always"]);
  next.unmount();
});

it("asks again for the next barcode after Just this once", async () => {
  online = () => null;
  const view = await miss();
  await tap("Just this once");
  expect(status()).toBe("This one’s new");
  view.unmount();
  await miss("036000291452");
  await wait(60_000);
  expect(status()).toBe("Look up packages online?");
  expect(sent().length).toBe(1);
});

it("looks the barcode up even when the switch can't be saved, and says so", async () => {
  const usual = bridge.getMockImplementation()!;
  bridge.mockImplementation(async (method: string, ...args: never[]) => {
    if (method === "barcodeOnlineAlways") throw Error("read-only");
    return usual(method, ...args);
  });
  online = () => cola;
  await miss();
  await tap("Always look up online");
  expect(sent()).toEqual([["00067000104022", "tap"]]);
  expect(status()).toBe("Found in Open Food Facts");
  expect(screen.getByRole("alert").textContent).toBe("Couldn’t save this setting. Try again in Settings.");
  expect(always).toBe(false);
});

it("opens an empty label with the barcode from the question", async () => {
  await miss();
  await tap("Add from the label instead");
  screen.getByRole("heading", { name: "Create custom food" });
  expect(screen.getByLabelText<HTMLInputElement>(/Barcode/).value).toBe("067000104022");
  expect(sent()).toEqual([]);
});

it("asks once for each reading of a barcode when the switch is on, and shows only that it is looking", async () => {
  always = true;
  online = () => null;
  const seen = new Set<string>();
  const watch = new MutationObserver(() => {
    const title = screen.queryByRole("status")?.textContent;
    if (title) seen.add(title);
  });
  watch.observe(document.body, { childList: true, subtree: true, characterData: true });
  const view = await miss("01234558");
  expect(status()).toBe("Looking up…");
  await wait(600);
  expect(sent()).toEqual([]);
  await wait(60_000);
  expect(sent()).toEqual([["00012345000058", "always"], ["00000001234558", "always"]]);
  expect(status()).toBe("This one’s new");
  screen.getByText("Add its label once. After that, every search opens it.");
  expect([...seen]).toEqual(["Looking up…", "This one’s new"]);
  watch.disconnect();
  blameless();
  view.unmount();

  // More digits followed, so the first eight were not the barcode.
  const partial = await miss("06700010");
  await wait(600);
  partial.unmount();
  await wait(60_000);
  expect(sent().length).toBe(2);
});

it("believes the host when the switch was turned off elsewhere", async () => {
  always = true;
  online = () => false;
  await miss();
  await wait(1000);
  expect(sent().length).toBe(1);
  expect(status()).toBe("Look up packages online?");
  await wait(60_000);
  expect(sent().length).toBe(1);
});

it("offers another try without a connection and keeps the name of a product without nutrition", async () => {
  await miss();
  await tap("Just this once");
  expect(status()).toBe("No connection");
  screen.getByText("Try again, or add it from the label.");
  button("Add from the label");
  online = () => ({ name: "Cherry cola", brand: "Sample", nutrients: {}, per: "g", serving: null });
  await tap("Try again");
  expect(status()).toBe("Cherry cola · Sample");
  screen.getByText("Add the nutrition from its label.");
  blameless();
  await tap("Add nutrition");
  screen.getByRole("heading", { name: "Create custom food" });
  expect(screen.getByLabelText<HTMLInputElement>("Food name *").value).toBe("Cherry cola");
  expect(screen.getByLabelText<HTMLInputElement>(/Barcode/).value).toBe("00067000104022");
  expect(screen.getByLabelText<HTMLInputElement>("Calories").value).toBe("");
});

it("says when Open Food Facts is busy, and waits to be asked again", async () => {
  await miss();
  online = () => "limited";
  await tap("Just this once");
  expect(status()).toBe("Open Food Facts is busy");
  await wait(300_000);
  expect(sent().length).toBe(1);
  online = () => cola;
  await tap("Try again");
  expect(status()).toBe("Found in Open Food Facts");
});

it("looks online only after the extra barcodes", async () => {
  always = true;
  library = "ready";
  bridge.mockImplementation(async (method: string) => method === "barcodeStatus" ? { state: library, bytes: 0 }
    : method === "barcodeOnlineStatus" ? { always } : { name: "Oats", brand: "", nutrients: { 1008: 379 } });
  await miss();
  await wait(60_000);
  expect(sent()).toEqual([]);
  expect(button(/Oats/).textContent).toContain("379 kcal / 100 g");
  screen.getByText(/Lethio build 19/);
});

it("keeps the switch in Settings, off until it is saved", async () => {
  render(<BarcodeLookup />);
  const toggle = screen.getByRole<HTMLInputElement>("checkbox", { name: "Always look up barcodes online" });
  expect(toggle.disabled).toBe(true);
  await wait();
  expect([toggle.disabled, toggle.checked]).toEqual([false, false]);
  bridge.mockRejectedValueOnce(Error("read-only"));
  fireEvent.click(toggle);
  await wait();
  screen.getByRole("alert");
  expect(toggle.checked).toBe(false);
  fireEvent.click(toggle);
  await wait();
  expect([toggle.checked, always]).toEqual([true, true]);
  expect(sent()).toEqual([]);
});

const library112 = 111_624_192;
it("downloads more barcodes from Settings, only after a review", async () => {
  let bytes = 0;
  const usual = bridge.getMockImplementation()!;
  bridge.mockImplementation(async (method: string, ...args: never[]) => {
    if (method === "barcodeDownload") library = "downloading";
    if (method === "barcodeCancel") library = "missing";
    if (/^barcode(Status|Download|Cancel)$/.test(method)) return { state: library, bytes };
    return usual(method, ...args);
  });
  const asked = () => bridge.mock.calls.map(([method]) => method).filter(method => /Download|Cancel/.test(method));
  render(<BarcodeLookup />);
  await wait();
  await tap("Get more barcodes");
  screen.getByText(/520,432 packaged foods.*This computer downloads the full file from GitHub/s);
  await tap("Not now");
  await tap("Get more barcodes");
  expect(asked()).toEqual([]);
  await tap("Download · 112 MB");
  expect(asked()).toEqual(["barcodeDownload"]);
  bytes = library112 / 2;
  await wait(750);
  expect(status()).toBe("Downloading barcodes · 50%");
  await tap("Cancel download");
  expect(asked()).toEqual(["barcodeDownload", "barcodeCancel"]);
  await tap("Get more barcodes");
  await tap("Download · 112 MB");
  library = "error";
  await wait(750);
  screen.getByText(/Couldn’t download or verify the library/);
  await tap("Download · 112 MB");
  library = "ready";
  await wait(750);
  expect(status()).toBe("520,432 packaged foods are ready to use offline.");
  expect(screen.queryByRole("button")).toBeNull();
  expect(sent()).toEqual([]);
});

it("says in Settings when the web host keeps downloads off", async () => {
  library = "disabled";
  render(<BarcodeLookup web />);
  await wait();
  await tap("Get more barcodes");
  screen.getByText("NUTRITERM_WEB_BARCODE_DOWNLOADS=1");
  expect(screen.queryByRole("button", { name: /Download/ })).toBeNull();
});
