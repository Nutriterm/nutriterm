// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, fireEvent, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

const { addDiaryEntryMock, routerRefreshMock, fetchPortionsMock } = vi.hoisted(() => ({
  addDiaryEntryMock: vi.fn(),
  routerRefreshMock: vi.fn(),
  fetchPortionsMock: vi.fn(),
}));

vi.mock("./actions", () => ({ addDiaryEntry: addDiaryEntryMock }));
vi.mock("./frequent-foods-actions", () => ({
  getFrequentFoodIds: vi.fn(async () => []),
}));
vi.mock("./CreateFoodModal", () => ({ CreateFoodModal: () => null }));
vi.mock("./ReportFoodDialog", () => ({ ReportFoodDialog: () => null }));
vi.mock("./portions", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./portions")>()),
  fetchPortions: fetchPortionsMock,
}));
vi.mock("next/navigation", () => ({
  useRouter: () => ({ refresh: routerRefreshMock }),
}));

import { FoodSearchModal } from "./FoodSearchModal";
import { getFrequentFoodIds } from "./frequent-foods-actions";

const BANANA = {
  id: 173944,
  description: "Bananas, raw",
  brand: null,
  source: "sr_legacy",
  kcal: 89,
  protein: 1.1,
  carbs: 22.8,
  fat: 0.3,
};

function stubSearch(status: number, body: unknown) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => ({ ok: status < 300, status, json: async () => body }) as Response),
  );
}

function search(text: string) {
  fireEvent.change(screen.getByPlaceholderText(/search 840,000\+ foods/i), {
    target: { value: text },
  });
}

beforeEach(() => {
  addDiaryEntryMock.mockReset().mockResolvedValue({ ok: true });
  routerRefreshMock.mockReset();
  fetchPortionsMock.mockReset().mockResolvedValue([]);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("FoodSearchModal", () => {
  it("adds the food and closes", async () => {
    stubSearch(200, { results: [BANANA] });
    const onClose = vi.fn();
    render(<FoodSearchModal date="2026-04-01" meals={["Lunch"]} onClose={onClose} />);
    search("banana");
    fireEvent.click(await screen.findByText("Bananas, raw"));
    fireEvent.click(screen.getByRole("button", { name: /add to diary/i }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(addDiaryEntryMock).toHaveBeenCalledWith(
      expect.objectContaining({ date: "2026-04-01", meal: "Lunch", food_id: BANANA.id }),
    );
    expect(routerRefreshMock).toHaveBeenCalled();
  });

  it("uses the portions in the frequent list without another food request", async () => {
    vi.mocked(getFrequentFoodIds).mockResolvedValueOnce([BANANA.id]);
    stubSearch(200, { foods: [{ ...BANANA, portions: [{ g: 118, desc: "Medium" }] }] });
    render(<FoodSearchModal date="2026-04-01" meals={["Lunch"]} onClose={vi.fn()} />);
    fireEvent.click(await screen.findByText(BANANA.description));
    expect(screen.getByRole("spinbutton")).toHaveValue("100");
    fireEvent.click(screen.getByRole("button", { name: /grams/ }));
    fireEvent.click(screen.getByRole("option", { name: "Medium" }));
    expect(screen.getByRole("spinbutton")).toHaveValue("1");
    expect(await screen.findByText(/= 118 g/)).toBeInTheDocument();
    expect(fetchPortionsMock).not.toHaveBeenCalled();
  });

  it("keeps the current pick's serving when a previous pick finishes last", async () => {
    const second = { ...BANANA, id: 82, description: "Second food" };
    stubSearch(200, { results: [BANANA, second] });
    let finish!: (value: unknown) => void;
    const first = new Promise((resolve) => { finish = resolve; });
    fetchPortionsMock.mockReturnValueOnce(first).mockResolvedValueOnce([{ g: 22, desc: "small" }]);
    render(<FoodSearchModal date="2026-04-01" meals={["Lunch"]} onClose={vi.fn()} />);
    search("sample");
    fireEvent.click(await screen.findByText(BANANA.description));
    fireEvent.click(screen.getByRole("button", { name: /back/i }));
    fireEvent.click(screen.getByText(second.description));
    fireEvent.click(screen.getByRole("button", { name: /grams/ }));
    fireEvent.click(await screen.findByRole("option", { name: "small" }));
    await screen.findByText(/= 22 g/);
    await act(async () => { finish([{ g: 88, desc: "old" }]); await first; });
    fireEvent.click(screen.getByRole("button", { name: /add to diary/i }));
    await waitFor(() => expect(addDiaryEntryMock).toHaveBeenCalledWith(
      expect.objectContaining({ food_id: second.id, gram_weight: 22 }),
    ));
  });

  it("does not change 100 g on load and preserves typed grams across units", async () => {
    stubSearch(200, { results: [BANANA] });
    fetchPortionsMock.mockResolvedValueOnce([{ g: 50, desc: "small" }, { g: 0, desc: "unknown" }]);
    render(<FoodSearchModal date="2026-04-01" meals={["Lunch"]} onClose={vi.fn()} />);
    search("banana");
    fireEvent.click(await screen.findByText(BANANA.description));
    const qty = screen.getByRole("spinbutton");
    expect(qty).toHaveValue("100");
    fireEvent.change(qty, { target: { value: "0" } });
    expect(screen.getByRole("button", { name: /add to diary/i })).toBeDisabled();
    fireEvent.change(qty, { target: { value: "37.5" } });
    fireEvent.click(screen.getByRole("button", { name: /grams/ }));
    expect(screen.queryByRole("option", { name: "unknown" })).toBeNull();
    fireEvent.click(await screen.findByRole("option", { name: "small" }));
    expect(qty).toHaveValue("0.75");
    fireEvent.click(screen.getByRole("button", { name: /add to diary/i }));
    await waitFor(() => expect(addDiaryEntryMock).toHaveBeenCalledWith(
      expect.objectContaining({ serving_qty: 0.75, serving_unit: "small", gram_weight: 37.5 }),
    ));
  });

  it("offers late portions without replacing grams already typed", async () => {
    stubSearch(200, { results: [BANANA] });
    let finish!: (value: unknown) => void;
    const pending = new Promise((resolve) => { finish = resolve; });
    fetchPortionsMock.mockReturnValueOnce(pending);
    render(<FoodSearchModal date="2026-04-01" meals={["Lunch"]} onClose={vi.fn()} />);
    search("banana");
    fireEvent.click(await screen.findByText(BANANA.description));
    fireEvent.change(screen.getByRole("spinbutton"), { target: { value: "37.5" } });
    await act(async () => { finish([{ g: 118, desc: "Medium" }]); await pending; });
    expect(screen.getByRole("spinbutton")).toHaveValue("37.5");
    fireEvent.click(screen.getByRole("button", { name: /grams/i }));
    expect(screen.getByRole("option", { name: /Medium/ })).toBeInTheDocument();
  });

  it("cancels old searches and ignores late replies even if the transport still delivers them", async () => {
    let finish!: (value: unknown) => void;
    const old = new Promise((resolve) => { finish = resolve; });
    const answer = (description: string) => ({
      ok: true, json: async () => ({ results: [{ ...BANANA, description }] }),
    });
    const fetchMock = vi.fn().mockReturnValueOnce(old).mockResolvedValueOnce(answer("New results"));
    vi.stubGlobal("fetch", fetchMock);
    render(<FoodSearchModal date="2026-04-01" meals={["Lunch"]} onClose={vi.fn()} />);
    search("old");
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(1));
    search("new");
    expect(fetchMock.mock.calls[0][1].signal.aborted).toBe(true);
    await screen.findByText("New results");
    await act(async () => { finish(answer("Old results")); await old; });
    expect(screen.queryByText("Old results")).toBeNull();
    expect(screen.getByText("New results")).toBeInTheDocument();
  });

  describe("a supplement", () => {
    // What the catalog answers for one with no calories on its label.
    const VITAMIN = {
      id: 500123,
      description: "Vitamin D3",
      brand: "Acme",
      source: "dsld",
      kcal: null,
      protein: 2,
      carbs: null,
      fat: 1,
    };

    async function pick(food: unknown) {
      stubSearch(200, { results: [food] });
      render(<FoodSearchModal date="2026-04-01" meals={["Lunch"]} onClose={vi.fn()} />);
      search("vitamin");
      const result = await screen.findByText("Vitamin D3");
      await act(async () => { fireEvent.click(result); });
    }

    it("keeps a portion under a gram, rather than rounding it up to 1 g", async () => {
      fetchPortionsMock.mockResolvedValue([{ g: 0.4, desc: "1 capsule" }]);
      await pick(VITAMIN);
      expect(await screen.findByText(/= 0\.4 g/)).toBeInTheDocument();
      fireEvent.click(screen.getByRole("button", { name: /add to diary/i }));
      await waitFor(() => expect(addDiaryEntryMock).toHaveBeenCalled());
      expect(addDiaryEntryMock.mock.calls[0][0].gram_weight).toBeCloseTo(0.4);
    });

    it("is counted in servings and never in grams when its label has no weight", async () => {
      fetchPortionsMock.mockResolvedValue([{ unit: "label serving", description: "1 serving", gram_weight: 100 }]);
      const whey = {
        ...VITAMIN, kcal: 110, protein: 24, per_serving: true,
        default_portion: { description: "1 serving", gram_weight: 100 },
      };
      stubSearch(200, { results: [whey, BANANA] });
      render(<FoodSearchModal date="2026-04-01" meals={["Lunch"]} onClose={vi.fn()} />);
      search("vitamin");
      const row = (await screen.findByText("Vitamin D3")).closest("button")!;
      expect(row).toHaveTextContent("per serving");
      expect(screen.getByText(BANANA.description).closest("button")).not.toHaveTextContent("per serving");
      await act(async () => { fireEvent.click(row); });
      const dialog = screen.getByRole("dialog");
      const qty = screen.getByRole("spinbutton");
      expect(qty).toHaveValue("1");
      expect(dialog).toHaveTextContent("110 kcal");
      fireEvent.click(screen.getByRole("button", { name: /1 serving/ }));
      expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(["1 serving"]);
      expect(dialog).not.toHaveTextContent(/\d g\b/);
      fireEvent.change(qty, { target: { value: "2" } });
      fireEvent.click(screen.getByRole("button", { name: /add to diary/i }));
      await waitFor(() => expect(addDiaryEntryMock).toHaveBeenCalledWith(
        expect.objectContaining({ serving_qty: 2, serving_unit: "1 serving", gram_weight: 200 }),
      ));
    });

    it("shows the macros it has when it has no calories", async () => {
      await pick(VITAMIN);
      const dialog = await screen.findByRole("dialog");
      // Without a labelled portion, wait for an explicit amount.
      expect(screen.getByRole("button", { name: /add to diary/i })).toBeDisabled();
      fireEvent.change(screen.getByRole("spinbutton"), { target: { value: "100" } });
      expect(dialog).toHaveTextContent("2P");
      expect(dialog).toHaveTextContent("1F");
      expect(dialog).not.toHaveTextContent(/\bkcal\b/);
      expect(dialog).not.toHaveTextContent(/\dC\b/);
    });

    it("shows no preview at all when it has nothing to show", async () => {
      await pick({ ...VITAMIN, protein: null, fat: null });
      expect(await screen.findByRole("dialog")).not.toHaveTextContent(/\d[PCF]\b/);
    });

    it("does not invent a serving for an empty quantity", async () => {
      await pick(VITAMIN);
      const qty = await screen.findByRole("spinbutton");
      fireEvent.change(qty, { target: { value: "" } });
      fireEvent.click(screen.getByRole("button", { name: /add to diary/i }));
      expect(screen.getByRole("button", { name: /add to diary/i })).toBeDisabled();
      expect(addDiaryEntryMock).not.toHaveBeenCalled();
    });
  });

  it("shows a refused add and stays open, instead of closing as if saved", async () => {
    stubSearch(200, { results: [BANANA] });
    addDiaryEntryMock.mockResolvedValue({ error: "You've reached today's limit." });
    const onClose = vi.fn();
    render(<FoodSearchModal date="2026-04-01" meals={["Lunch"]} onClose={onClose} />);
    search("banana");
    fireEvent.click(await screen.findByText("Bananas, raw"));
    fireEvent.click(screen.getByRole("button", { name: /add to diary/i }));
    // Announced to screen readers, not just painted red.
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "You've reached today's limit.",
    );
    expect(onClose).not.toHaveBeenCalled();
    // The error can paint a moment before the transition ends and the
    // button leaves "Adding..." (seen on a busy machine).
    expect(await screen.findByRole("button", { name: /add to diary/i })).toBeEnabled();
  });

  it("says search is unavailable when the catalog fails, not 'No foods found'", async () => {
    stubSearch(503, { error: "unavailable" });
    render(<FoodSearchModal date="2026-04-01" meals={["Lunch"]} onClose={vi.fn()} />);
    search("banana");
    expect(await screen.findByText(/search is unavailable/i)).toBeInTheDocument();
    expect(screen.queryByText(/no foods found/i)).not.toBeInTheDocument();
  });

  it("is a modal dialog named by its heading, with a labelled search box", async () => {
    render(<FoodSearchModal date="2026-04-01" meals={["Lunch"]} onClose={vi.fn()} />);
    const dialog = screen.getByRole("dialog", { name: "Add food" });
    expect(dialog).toHaveAttribute("aria-modal", "true");
    expect(screen.getByRole("textbox", { name: "Search foods" })).toHaveFocus();
    // Let the frequent-foods load settle inside the test.
    expect(await screen.findByText(/start typing to search foods/i)).toBeInTheDocument();
  });

  it("names the dialog after the picked food and marks the chosen meal", async () => {
    stubSearch(200, { results: [BANANA] });
    render(
      <FoodSearchModal
        date="2026-04-01"
        meals={["Breakfast", "Lunch"]}
        defaultMeal="Lunch"
        onClose={vi.fn()}
      />,
    );
    search("banana");
    fireEvent.click(await screen.findByText("Bananas, raw"));
    expect(screen.getByRole("dialog", { name: "Bananas, raw" })).toBeInTheDocument();
    const meal = screen.getByRole("group", { name: "Meal" });
    expect(meal.querySelector('[aria-pressed="true"]')).toHaveTextContent("Lunch");
  });

  it("Escape in the open unit list closes the list, not the dialog", async () => {
    stubSearch(200, { results: [BANANA] });
    const onClose = vi.fn();
    const user = userEvent.setup();
    render(<FoodSearchModal date="2026-04-01" meals={["Lunch"]} onClose={onClose} />);
    search("banana");
    await user.click(await screen.findByText("Bananas, raw"));
    const unit = screen.getByRole("button", { name: /grams/ });

    await user.click(unit);
    expect(screen.getByRole("listbox")).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByRole("dialog", { name: "Bananas, raw" })).toBeInTheDocument();

    // With focus on an option, which leaves with the list, focus goes
    // back to the unit button.
    await user.click(unit);
    await user.tab();
    expect(screen.getByRole("option", { name: "grams" })).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    expect(unit).toHaveFocus();
    expect(onClose).not.toHaveBeenCalled();

    // With the list shut, Escape closes the dialog as before.
    await user.keyboard("{Escape}");
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("closes on Escape", async () => {
    const onClose = vi.fn();
    render(<FoodSearchModal date="2026-04-01" meals={["Lunch"]} onClose={onClose} />);
    await screen.findByText(/start typing to search foods/i);
    fireEvent.keyDown(document, { key: "Escape" });
    expect(onClose).toHaveBeenCalled();
  });
});
