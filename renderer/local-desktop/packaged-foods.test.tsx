// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { FoodSearchModal } from "../src/app/app/diary/FoodSearchModal";

const { bridge, addDiaryEntry, createCustomFood } = vi.hoisted(() => ({
  bridge: vi.fn(), addDiaryEntry: vi.fn(), createCustomFood: vi.fn(),
}));
vi.mock("./diary", () => ({ local: bridge }));
vi.mock("../src/app/app/diary/actions", () => ({ addDiaryEntry, createCustomFood, addQuickCalories: vi.fn() }));
vi.mock("../src/app/app/diary/frequent-foods-actions", () => ({ getFrequentServings: async () => [] }));
vi.mock("../src/app/app/installed/mode", () => ({ localDiary: true }));
vi.mock("next/navigation", () => ({ useRouter: () => ({ refresh: vi.fn() }) }));

const own = (id: number, description: string, leads: boolean) => ({
  id, description, leads, brand: null, source: "sr_legacy", kcal: 100, protein: 1, carbs: 2, fat: 3,
});
const packaged = (gtin: string, description: string, brand = "Example", portion = { description: "100 g", gram_weight: 100 }) => ({
  gtin, description, brand, nutrients: { 1008: 60, 1003: 10 }, per: "g", default_portion: portion,
  kcal: 60, protein: 10, carbs: null, fat: null,
});
let diary: ReturnType<typeof own>[];
let library: () => unknown;
let online: (words: string) => unknown;

beforeEach(() => {
  vi.useFakeTimers();
  diary = [];
  library = () => ({ preparing: false, limited: false, foods: [] });
  online = () => { throw Error("unexpected online search"); };
  addDiaryEntry.mockReset().mockResolvedValue({ ok: true });
  createCustomFood.mockReset().mockResolvedValue({ ok: true });
  bridge.mockReset().mockImplementation(async (method: string, ...args: string[]) => {
    if (method === "barcodeSearch") return library();
    if (method === "barcodeOnlineSearch") return online(args[0]);
    if (method === "barcodeStatus") return { state: "missing", bytes: 0 };
    if (method === "barcodeOnlineStatus") return { always: true };
    if (method === "barcodeOnlineLookup") return null;
    throw Error(method);
  });
  vi.stubGlobal("fetch", async (url: string) => Response.json(
    url.startsWith("/api/catalog/search") ? { results: diary } : { portions: [] }));
});
afterEach(() => { cleanup(); vi.useRealTimers(); vi.unstubAllGlobals(); });

const wait = (ms = 0) => act(() => vi.advanceTimersByTimeAsync(ms));
const calls = (name: string) => bridge.mock.calls.filter(([method]) => method === name).map(([, ...args]) => args);
const box = () => screen.getByRole<HTMLInputElement>("textbox", { name: "Search foods" });
const button = (name: string | RegExp) => screen.getByRole<HTMLButtonElement>("button", { name });
const tap = (name: string | RegExp) => { fireEvent.click(button(name)); return wait(); };
const rows = () => [...document.querySelectorAll("[data-food-choice]")]
  .map(row => row.querySelector(".truncate")?.textContent ?? row.textContent);
async function open() {
  const onClose = vi.fn();
  render(<FoodSearchModal date="2031-04-20" meals={["Lunch", "Dinner"]} onClose={onClose} />);
  await wait();
  return onClose;
}
async function type(text: string, ms = 1000) {
  fireEvent.change(box(), { target: { value: text } });
  await wait(ms);
}

it("sends words only from Search online", async () => {
  diary = [own(1, "Oats, raw", true)];
  online = words => [packaged("00067000104022", `Found ${words}`)];
  await open();
  for (const text of ["o", "oa", "oat", "Oat DRINK!"]) await type(text, 60);
  await wait(60_000);
  fireEvent.keyDown(box(), { key: "Enter" });
  await wait();
  await tap("Back");
  await wait(60_000);
  expect(calls("barcodeOnlineSearch")).toEqual([]);
  // The barcode switch is on here. It is only for barcodes.
  expect(calls("barcodeOnlineLookup")).toEqual([]);

  expect(button("Search online").getAttribute("aria-describedby")).toBe("online-words");
  screen.getByText("Sends only these words to Open Food Facts.");
  await tap("Search online");
  expect(calls("barcodeOnlineSearch")).toEqual([["oat drink"]]);
  const section = within(screen.getByRole("region", { name: "Open Food Facts" }));
  section.getByText("Found oat drink");
  section.getByText("Example");
  expect(screen.queryByRole("button", { name: "Search online" })).toBeNull();
  // The answer stays with its words, and they aren't sent again.
  await type("oat drinks");
  expect(rows()).toEqual(["Oats, raw", "Search online"]);
  await type("OAT  drink");
  expect(rows()).toEqual(["Oats, raw", "Found oat drink"]);
  expect(calls("barcodeOnlineSearch").length).toBe(1);
});

it("raises no keyboard over the camera's button, and never starts the camera itself", async () => {
  let touch = true;
  const acquire = vi.fn(async () => { throw new DOMException("", "NotAllowedError"); });
  vi.stubGlobal("matchMedia", (query: string) => ({ matches: touch || !query.includes("hover") }));
  vi.stubGlobal("navigator", { mediaDevices: { getUserMedia: acquire } });
  const number = () => screen.getByLabelText<HTMLInputElement>("Package number");
  const reopen = async () => { cleanup(); await open(); await tap("Barcode"); };

  await reopen();
  expect(document.activeElement).toBe(number()); // It can only be typed.
  vi.stubGlobal("BarcodeDetector", class {});
  await reopen();
  expect(document.activeElement).toBe(screen.getByRole("dialog"));
  touch = false; // A narrow window on a computer.
  await reopen();
  expect(document.activeElement).toBe(number());
  expect(acquire).not.toHaveBeenCalled();
  await tap("Scan with camera");
  expect(acquire).toHaveBeenCalledOnce();
  fireEvent.change(number(), { target: { value: "067000104022" } });
  await wait(1000);
  screen.getByText("Looking up…");
});

it("has nothing to send for a barcode, one letter or no letters", async () => {
  await open();
  for (const text of ["7", "a", "12 34", "%%", "067000104022"]) {
    await type(text);
    expect(screen.queryByRole("button", { name: "Search online" }), text).toBeNull();
  }
  expect(calls("barcodeSearch")).toEqual([]);
});

it("says why an online search brought nothing, and never repeats it", async () => {
  await open();
  await type("skyr");
  screen.getByText(/No foods found for/);
  let answer!: (value: unknown) => void;
  online = () => new Promise(resolve => { answer = resolve; });
  button("Search online").focus();
  await tap("Search online");
  screen.getByText("Searching online…");
  expect(document.activeElement?.textContent).toContain("Searching online…");
  answer("limited");
  await wait(300_000);
  screen.getByText("Open Food Facts limits requests. Try again in a minute.");
  expect(calls("barcodeOnlineSearch").length).toBe(1);
  online = () => { throw Error("offline"); };
  await tap("Try again");
  screen.getByText("Couldn’t reach Open Food Facts. Check your connection.");
  online = () => [];
  await tap("Try again");
  screen.getByText("Open Food Facts has no match with nutrition facts.");
  expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
  button(/Create a custom food/);
  expect(calls("barcodeOnlineSearch").length).toBe(3);
});

it("puts the library's foods after the diary's own matches and saves one when it is logged", async () => {
  diary = [own(1, "Cookies with skyr", false), own(-3, "My skyr", true), own(2, "Dip, skyr", false)];
  const foods = Array.from({ length: 24 }, (_, i) => packaged(`000000000010${i + 10}`, `Skyr ${i}`));
  foods[0] = packaged("00067000104022", "Skyr", "Dairy", { description: "serving", gram_weight: 150 });
  library = () => ({ preparing: false, limited: true, foods });
  const onClose = await open();
  await type("skyr");
  expect(calls("barcodeSearch")).toEqual([["skyr", navigator.language]]);
  expect(rows().slice(0, 4)).toEqual(["Cookies with skyr", "My skyr", "Skyr", "Skyr 1"]);
  expect(rows().slice(-3)).toEqual(["Show more packaged foods", "Dip, skyr", "Search online"]);
  await tap("Show more packaged foods");
  await wait(50);
  expect(document.activeElement?.textContent).toContain("Skyr 10");
  expect(rows()).toHaveLength(3 + 24 + 1);
  screen.getByText("First 24 results. Add a brand to narrow your search.");

  await tap(/^Skyr\s*Dairy/);
  screen.getByRole("heading", { name: "Skyr" });
  screen.getByText("Dairy");
  screen.getByText("Open Food Facts · ODbL");
  fireEvent.change(screen.getByLabelText("Quantity"), { target: { value: "2" } });
  await tap("Add to diary");
  expect(addDiaryEntry).not.toHaveBeenCalled();
  expect(createCustomFood).toHaveBeenCalledWith({
    date: "2031-04-20", meal: "Lunch", serving_qty: 2, gtin: "00067000104022", description: "Skyr", brand: "Dairy",
    nutrients: { 1008: 60, 1003: 10 }, serving_name: "serving", serving_weight_g: 150,
    logged: { serving_unit: "serving", gram_weight: 300 },
  });
  expect(onClose).toHaveBeenCalled();
  expect(calls("barcodeOnlineSearch")).toEqual([]);
});

it("opens the first food shown on Enter, also when it is pressed before the library answers", async () => {
  diary = [own(1, "Cookies with skyr", false)];
  library = () => ({ preparing: false, limited: false, foods: [packaged("00067000104022", "Skyr", "")] });
  await open();
  await type("skyr", 0);
  fireEvent.keyDown(box(), { key: "Enter" });
  await wait(1000);
  screen.getByRole("heading", { name: "Skyr" });
  // Without a serving on its label, 100 g is a weight.
  expect(screen.getByLabelText<HTMLInputElement>("Quantity").value).toBe("100");
  await tap("Add to diary");
  expect(createCustomFood).toHaveBeenCalledWith(expect.objectContaining({
    serving_qty: 100, brand: null, serving_name: "100 g", serving_weight_g: 100,
    logged: { serving_unit: "g", gram_weight: 100 },
  }));
  cleanup();

  diary = [own(1, "Skyr, plain", true)];
  await open();
  await type("skyr", 0);
  fireEvent.keyDown(box(), { key: "Enter" });
  await wait();
  screen.getByRole("heading", { name: "Skyr, plain" });
});

it("waits for the library's names, and works without the library", async () => {
  let ready = false;
  library = () => ({ preparing: !ready, limited: false, foods: ready ? [packaged("00067000104022", "Skyr")] : [] });
  await open();
  await type("skyr");
  screen.getByText("Preparing packaged foods…");
  expect(screen.queryByText(/No foods found/)).toBeNull();
  button("Search online");
  ready = true;
  await wait(2000);
  expect(rows()).toEqual(["Skyr", "Search online"]);
  await wait(60_000);
  expect(calls("barcodeSearch").length).toBe(2);
  library = () => { throw Error("busy"); };
  await type("oats");
  screen.getByText(/No foods found for/);
});
