// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { dailyCalorieBudget, type Profile } from "../src/lib/nutrition";
import { composeDiaryDay } from "../src/lib/diary-summary";
import { findMetric } from "../src/lib/trends/metrics";
import { trendSeries } from "../src/lib/trends/series";
import { CalendarPicker } from "../src/app/app/CalendarPicker";
import { DailyNote, EntryActions, QuickWeightLog, WaterControls } from "../src/app/app/diary/DiaryActions";
import { EntryAmount } from "../src/app/app/diary/MealDetails";
import { fetchPortions, loggedAmount } from "../src/app/app/diary/portions";
import { ActivitySearchModal } from "../src/app/app/diary/ActivitySearchModal";
import { FoodSearchModal } from "../src/app/app/diary/FoodSearchModal";

const mocks = vi.hoisted(() => ({
  moveDiaryEntry: vi.fn(),
  updateDiaryEntryServing: vi.fn(async () => ({})),
  logWeight: vi.fn(),
  saveNote: vi.fn(),
  setSetting: vi.fn(),
  deleteWeight: vi.fn(),
  searchActivityCatalog: vi.fn(),
  getFrequentServings: vi.fn(),
  refresh: vi.fn(),
}));
vi.mock("../src/app/app/diary/actions", () => mocks);
vi.mock("../src/app/app/diary/frequent-foods-actions", () => mocks);
vi.mock("../src/app/app/diary/activity-catalog-actions", () => ({
  getRecentCatalogActivities: vi.fn(async () => []),
  searchActivityCatalog: mocks.searchActivityCatalog,
}));
vi.mock("../src/app/app/diary/portions", async importOriginal => ({
  ...await importOriginal<typeof import("../src/app/app/diary/portions")>(),
  fetchPortions: vi.fn(async () => [{ g: 240, desc: "cup" }]),
}));
vi.mock("../src/app/app/settings/actions", () => ({ setSetting: mocks.setSetting }));
vi.mock("../src/app/app/installed/mode", () => ({ localDiary: true }));
vi.mock("next/navigation", () => ({
  useRouter: () => ({ refresh: mocks.refresh }),
  useSearchParams: () => new URLSearchParams(),
}));

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.clearAllMocks();
});

it.each([["pat", 1, "1"], ["g", 1, "1"], ["slice", 2, "2"]])(
  "saves a new unit for a food logged in %s when the number stays the same", async (unit, qty, typed) => {
    render(<EntryActions entryId="4" foodId={7} currentGrams={unit === "g" ? 1 : 10} currentQty={qty}
      currentUnit={unit} currentMeal="Lunch" open />);
    fireEvent.click(screen.getByRole("button", { name: new RegExp("^" + (unit === "g" ? "grams" : unit)) }));
    fireEvent.click(await screen.findByRole("option", { name: /^cup/ }));
    fireEvent.change(screen.getByLabelText("Quantity"), { target: { value: typed } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(mocks.updateDiaryEntryServing).toHaveBeenCalledWith(expect.objectContaining({
      id: "4", serving_qty: qty, serving_unit: "cup", gram_weight: qty * 240,
    })));
  });

it("shows the new relative day on focus after midnight without navigating", () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date(2031, 4, 10, 23, 58));
  render(<CalendarPicker date="2031-05-10" basePath="/app/diary" />);
  expect(screen.getByText("Today")).toBeInTheDocument();
  vi.setSystemTime(new Date(2031, 4, 11, 6, 58));
  fireEvent.focus(window);
  expect(screen.getByText("Yesterday")).toBeInTheDocument();
});

it("does not log rounded values or clear an earlier day's reading", async () => {
  const date = "2031-05-11";
  const { rerender } = render(<QuickWeightLog date={date} currentWeight={70.25} />);
  fireEvent.blur(screen.getByRole("spinbutton"));
  expect(mocks.logWeight).not.toHaveBeenCalled();
  rerender(<QuickWeightLog date={date} currentWeight={70} readingDate="2031-05-10" />);
  const input = screen.getByRole("spinbutton");
  expect(input).toHaveValue("");
  expect(input).toHaveAttribute("placeholder", "—");
  expect(screen.getByText(/Last 70.0 kg/)).toHaveAttribute("data-previous", "2031-05-10");
  fireEvent.blur(input);
  expect(mocks.deleteWeight).not.toHaveBeenCalled();
  fireEvent.change(input, { target: { value: "70" } });
  fireEvent.blur(input);
  await waitFor(() => expect(mocks.logWeight).toHaveBeenCalledWith({ date, weight: 70, seen: null }));
});

it("preserves an unsaved journal draft and retries exactly that text", async () => {
  const date = "2031-05-11";
  vi.spyOn(window, "alert").mockImplementation(() => {});
  mocks.saveNote.mockResolvedValueOnce({ error: "Unavailable" }).mockResolvedValueOnce({ ok: true });
  render(<DailyNote date={date} currentNote="Yesterday" />);
  fireEvent.click(screen.getByText("Yesterday"));
  fireEvent.change(screen.getByLabelText("Daily note"), { target: { value: "Today" } });
  fireEvent.click(screen.getByText("Save"));
  const retry = await screen.findByText("Retry");
  // It is there a moment before it can be pressed.
  await waitFor(() => expect(retry).toBeEnabled());
  expect(screen.getByLabelText("Daily note")).toHaveValue("Today");
  fireEvent.click(retry);
  await waitFor(() => expect(mocks.saveNote).toHaveBeenCalledTimes(2));
  expect(mocks.saveNote).toHaveBeenLastCalledWith(date, "Today", { seen: "Yesterday" });
});

it("knows there is no note right after clearing it, before the day is read again", async () => {
  const date = "2031-05-11";
  let read = () => {};
  mocks.refresh.mockReturnValueOnce(new Promise<void>(done => { read = done; }));
  mocks.saveNote.mockResolvedValue({ ok: true });
  const { rerender } = render(<DailyNote date={date} currentNote="Yesterday" />);
  fireEvent.click(screen.getByText("Yesterday"));
  fireEvent.change(screen.getByLabelText("Daily note"), { target: { value: "" } });
  fireEvent.click(screen.getByText("Save"));
  fireEvent.click(await screen.findByText("Add note"));
  rerender(<DailyNote date={date} currentNote={null} />);
  read();
  await waitFor(() => expect(screen.getByText("Save")).toBeEnabled());
  fireEvent.change(screen.getByLabelText("Daily note"), { target: { value: "Today" } });
  fireEvent.click(screen.getByText("Save"));
  await waitFor(() => expect(mocks.saveNote).toHaveBeenCalledTimes(2));
  // A different value would be refused as another program's change.
  expect(mocks.saveNote).toHaveBeenLastCalledWith(date, "Today", { seen: null });
});

it.each([["0.001", "1"], ["1000", "1000000"]])("accepts %s L as an exact water target", async (liters, ml) => {
  mocks.setSetting.mockResolvedValueOnce(true);
  render(<WaterControls date="2031-05-11" currentMl={0} targetMl={2500} />);
  fireEvent.click(screen.getByTitle("Click to change daily water goal"));
  const input = screen.getByLabelText("Daily water target in liters");
  fireEvent.change(input, { target: { value: liters } });
  fireEvent.blur(input);
  await waitFor(() => expect(mocks.setSetting).toHaveBeenCalledWith("water_target_ml", ml, { seen: "2500" }));
});

it("edits terminal grams directly in the row and saves the typed weight", async () => {
  render(<EntryAmount entry={{
    id: "4", foodId: 7, foodDescription: "Oats", foodBrand: null, macros: null,
    servingQty: 1.5, servingUnit: "150g", gramWeight: 150,
  }} />);
  fireEvent.click(screen.getByRole("button", { name: /Amount of Oats/ }));
  const input = screen.getByRole("textbox");
  expect(input).toHaveValue("150");
  fireEvent.change(input, { target: { value: "200" } });
  fireEvent.keyDown(input, { key: "Enter" });
  await waitFor(() => expect(mocks.updateDiaryEntryServing).toHaveBeenCalledWith({
    id: "4", serving_qty: 200, serving_unit: "g", gram_weight: 200,
    seen: { serving_qty: 1.5, serving_unit: "150g", gram_weight: 150 },
  }));
});

it("opens terminal grams without rounding them in the full editor", () => {
  render(<EntryActions entryId="4" foodId={null} currentGrams={150.5} currentQty={1.505}
    currentMeal="Lunch" allMeals={["Lunch"]} currentUnit="150g" open />);
  expect(screen.getByRole("spinbutton")).toHaveValue("150.5");
});

it("distinguishes terminal grams from named weight portions", () => {
  expect(loggedAmount(0.615, 0.00615, "0.61g")).toEqual({ qty: 0.615, portion: null });
  expect(loggedAmount(60, 2, "30g")).toEqual({ qty: 2, portion: { desc: "30g", g: 30 } });
  expect(loggedAmount(30, 1, "30g")).toEqual({ qty: 1, portion: { desc: "30g", g: 30 } });
  expect(loggedAmount(200, 2, "100g")).toEqual({ qty: 2, portion: { desc: "100g", g: 100 } });
});

it.each([
  [1, "4 oz", "4 oz · 113 g"], [2, "4 oz", "2 × 4 oz · 113 g"],
  [1, "cup", "1 cup · 113 g"], [0.5, "cup", "0.5 cup · 113 g"],
])("offers %s of %s again as %s", async (serving_qty, serving_unit, wanted) => {
  mocks.getFrequentServings.mockResolvedValueOnce([{
    id: 7, description: "Cottage cheese", brand: null, source: "sr_legacy",
    kcal: null, protein: null, carbs: null, fat: null,
    previous: { serving_qty, serving_unit, gram_weight: 113 },
  }]);
  render(<FoodSearchModal date="2031-05-11" meals={["Lunch"]} onClose={vi.fn()} />);
  const again = await screen.findByRole("button", { name: `Repeat Cottage cheese, ${wanted} in Lunch` });
  expect(again).toHaveTextContent(`+ ${wanted}`);
});

it("offers a supplement again by the serving, without a weight", async () => {
  mocks.getFrequentServings.mockResolvedValueOnce([{
    id: 7, description: "Whey isolate", brand: null, source: "dsld", per_serving: true,
    kcal: 110, protein: 24, carbs: null, fat: null,
    previous: { serving_qty: 2, serving_unit: "1 serving", gram_weight: 200 },
  }]);
  render(<FoodSearchModal date="2031-05-11" meals={["Lunch"]} onClose={vi.fn()} />);
  const again = await screen.findByRole("button", { name: "Repeat Whey isolate, 2 × 1 serving in Lunch" });
  expect(again).toHaveTextContent("+ 2 × 1 serving");
});

it("edits a supplement by the serving and never by weight", async () => {
  vi.mocked(fetchPortions).mockResolvedValueOnce([
    { unit: "label serving", description: "1 serving", gram_weight: 100 },
  ]);
  const { container, unmount } = render(<EntryActions entryId="4" foodId={7} currentGrams={50} currentQty={0.5}
    perServing currentMeal="Lunch" allMeals={["Lunch"]} currentUnit="1 serving" open />);
  await act(async () => {});
  expect(screen.getByRole("spinbutton")).toHaveValue("0.5");
  fireEvent.click(screen.getByRole("button", { name: /1 serving/ }));
  expect(screen.getAllByRole("option").map(o => o.textContent)).toEqual(["1 serving"]);
  expect(container).not.toHaveTextContent(/\d g\b/);
  unmount();
  render(<EntryAmount entry={{
    id: "4", foodId: 7, foodDescription: "Whey isolate", foodBrand: null, macros: null,
    servingQty: 0.5, servingUnit: "1 serving", gramWeight: 50, perServing: true,
  }} />);
  const amount = screen.getByRole("button", { name: /Amount of Whey isolate/ });
  expect(amount).toHaveTextContent("0.5 × 1 serving");
  expect(amount).not.toHaveTextContent(/50/);
});

it("knows from the day's foods which entries are counted in servings", () => {
  const food = (id: number, unit: string) => ({
    id, description: "Food", brand: null, source: "custom", category: null, nutrients: {},
    portions: [{ amount: 1, unit, gram_weight: 100, description: "1 serving" }],
  });
  const entries = [1, 2].map(id => ({
    id: String(id), date: "2031-05-11", meal: "Lunch", food_id: id, food_remote_id: null,
    serving_qty: 1, serving_unit: "1 serving", gram_weight: 100, sort_order: id,
  }));
  const day = composeDiaryDay("2031-05-11", {
    entries, foods: new Map([[1, food(1, "label serving")], [2, food(2, "serving")]]),
    keyOf: entry => entry.food_id, keyed: entries, activities: [], dailyMeals: ["Lunch"], note: null,
    weightOnDate: null, bodyFatOnDate: null, sleepHours: null, waterMl: 0, waterTargetRaw: null,
    profile: null, customTargets: [],
  } as Parameters<typeof composeDiaryDay>[1]);
  expect(day.meals[0].entries.map(entry => entry.perServing)).toEqual([true, false]);
});

it("keeps exact grams when moving a new quantity in a different unit", async () => {
  render(<EntryActions entryId="4" foodId={7} currentGrams={200} currentQty={200}
    currentMeal="Lunch" allMeals={["Lunch", "Dinner"]} currentUnit="g" open />);
  fireEvent.change(screen.getByRole("spinbutton"), {target:{value:"100"}});
  fireEvent.click(screen.getByRole("button", { name: /grams/i }));
  fireEvent.click(await screen.findByRole("option", { name: /cup/i }));
  fireEvent.click(screen.getByRole("button", { name:"Dinner" }));
  await waitFor(() => expect(mocks.moveDiaryEntry).toHaveBeenCalledWith("4", "Dinner", {
    serving_qty: 100 / 240, serving_unit: "cup", gram_weight: 100,
    seen: { serving_qty: 200, serving_unit: "g", gram_weight: 200, meal: "Lunch" },
  }));
});

it("keeps what is typed while the activities load, and tries again after a failure", async () => {
  const alert = vi.spyOn(window, "alert").mockImplementation(() => {});
  let resolve!: (rows: unknown[]) => void;
  mocks.searchActivityCatalog
    .mockRejectedValueOnce(new Error("Busy"))
    .mockImplementationOnce(() => new Promise(done => { resolve = done; }));
  render(<ActivitySearchModal date="2031-05-11" weightKg={70} onClose={() => {}}
    draft={{ name: "", kcal: "" }} onDraft={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "Try again" }));
  const input = screen.getByLabelText("Search activities");
  fireEvent.change(input, {target:{value:"ride"}});
  fireEvent.keyDown(input, { key: "Enter" });
  expect(screen.getByText("Loading activities…")).toBeInTheDocument();
  await act(async () => resolve([
    {id:1, name:"Morning run", category:"running", met:9, intensity:"vigorous"},
    {id:2, name:"New ride", category:"cycling", met:6, intensity:"moderate"},
  ]));
  expect(screen.getByText("New ride")).toBeInTheDocument();
  expect(screen.queryByText("Morning run")).not.toBeInTheDocument();
  expect(screen.queryByText(/Loading/)).not.toBeInTheDocument();
  expect(alert).not.toHaveBeenCalled();
});

it("uses the selected nutrition mode without losing saved macro targets", () => {
  function read(nutrition_mode: string, calorie_target: number | null = 2310) {
    const day = composeDiaryDay("2026-12-20", {
      entries: [], foods: new Map(), keyOf: () => 1, keyed: [{food_id: 1, gram_weight: 100}],
      activities: [], waterMl: 0, sleepHours: null, note: null, dailyMeals: [],
      weightOnDate: null, bodyFatOnDate: null, waterTargetRaw: null,
      profile: {activity_level:"custom", calorie_target, nutrition_mode,
        protein_pct:20, carbs_pct:50, fat_pct:30, additional_activity_kcal:0},
      references: {"1003":{rda:46,ul:null}, "1089":{rda:18,ul:45}},
      customTargets: [{nutrient_id:1003,rda:88,ul:111}],
    } as Parameters<typeof composeDiaryDay>[1]);
    const row = (id: string) => day.nutrientSummary.find(r => r.info.id === id)!;
    expect(day.targetEditorRows.find(r => r.id === "1003")?.currentRda).toBe(88);
    expect(row("1089").info.rda).toBe(18);
    return ["1003","1005","1004"].map(id => row(id).info.rda);
  }
  expect(read("macros")).toEqual([116,289,77]);
  expect(read("custom")).toEqual([116,289,77]);
  expect(read("recommended")[0]).toBe(46);
  expect(read("targets")[0]).toBe(88);
  expect(read("macros",null)).toEqual([null,null,null]);
});

it("matches terminal and phone daily goals while preserving total folate overrides", () => {
  const read = (calorie_target: number | null, overrides: [number, number | null, number | null][] = []) =>
    composeDiaryDay("2026-12-20", {
      entries: [], keyOf: () => 1, keyed: [{food_id: 1, gram_weight: 100}],
      foods: new Map([[1, {description:"Test", nutrients:{"1258":22,"1177":90,"1190":146,"1186":30}}]]),
      activities: [], waterMl: 0, sleepHours: null, note: null, dailyMeals: [],
      weightOnDate: null, bodyFatOnDate: null, waterTargetRaw: null,
      profile: {activity_level:"custom", calorie_target, nutrition_mode:"recommended", additional_activity_kcal:0},
      customTargets: overrides.map(([nutrient_id, rda, ul]) => ({nutrient_id, rda, ul})),
    } as Parameters<typeof composeDiaryDay>[1]);
  function rows(day: ReturnType<typeof read>) {
    return ["1258","1177","1190","1186"].map(id => {
      const row = day.nutrientSummary.find(r => r.info.id === id)!;
      const editor = day.targetEditorRows.find(r => r.id === id)!;
      expect([editor.currentRda, editor.currentUl]).toEqual([row.info.rda, row.info.ul]);
      return [row.info.rda, row.info.ul, row.consumed];
    });
  }
  expect(rows(read(2250))).toEqual([[25,25,22],[null,null,90],[400,null,146],[null,1000,30]]);
  const custom = read(1800, [[1258,18,null],[1177,321,900]]);
  expect(rows(custom)).toEqual([[18,20,22],[321,900,90],[400,null,146],[null,1000,30]]);
  expect(custom.nutrientSummary.find(r => r.info.id === "1258")?.overUl).toBe(true);
  expect(rows(read(1800, [[1258,null,19]]))[0]).toEqual([20,19,22]);
  expect(rows(read(null, [[1258,null,19]]))[0]).toEqual([null,19,22]);
});

it("derives saturated fat history from each recorded budget and respects fixed overrides", () => {
  const rows = [
    {date:"2026-12-18", values:{budget:2250}},
    {date:"2026-12-19", values:{}},
    {date:"2026-12-20", values:{budget:1800}},
  ] as Parameters<typeof trendSeries>[0];
  const metric = findMetric("nutrient:1258")!;
  expect(trendSeries(rows,0,3,metric).budgets).toEqual([25,null,20]);
  const fixed = trendSeries(rows,0,3,metric,undefined,undefined,{"1258":{rda:18,ul:19}});
  expect(fixed.budgets).toBeNull();
  expect(fixed.goals.map(goal=>goal.value)).toEqual([18,19]);
});

it("matches the Rust custom target calculation even without a weigh-in", () => {
  const profile: Profile = {
    activity_level:"custom", calorie_target:2000, age:null, sex:null, height_cm:null,
    additional_activity_kcal:100, weight_goal_kg_per_week:null, tef_enabled:false,
    protein_pct:30, carbs_pct:40, fat_pct:30,
  };
  expect(dailyCalorieBudget(profile, null, 75)).toBe(2175);
  expect(dailyCalorieBudget({...profile, activity_level:"light"}, null, 75)).toBeNull();
  expect(dailyCalorieBudget({...profile, calorie_target:null}, null, 75)).toBeNull();
});
