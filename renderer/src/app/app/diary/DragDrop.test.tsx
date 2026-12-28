// @vitest-environment jsdom
//
// Clicking a diary entry opens its editor in a pop-up. It has to be a
// real modal dialog: named after the food, Tab kept inside, Escape
// closes and focus goes back to the row. Escape in its open unit list
// closes only the list.

import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import { renderToString } from "react-dom/server";
import userEvent from "@testing-library/user-event";

vi.mock("./actions", () => ({
  reorderMealEntries: vi.fn(),
  reorderDailyMeals: vi.fn(),
  // Sibling stubs to keep the import graph happy — DiaryActions.tsx
  // imports many actions from this module.
  deleteDiaryEntry: vi.fn(),
  updateDiaryEntryServing: vi.fn(),
  moveDiaryEntry: vi.fn(),
  deleteDailyMeal: vi.fn(),
  addDailyMeal: vi.fn(),
  renameDailyMeal: vi.fn(),
  addDiaryEntry: vi.fn(),
  clearDay: vi.fn(),
  clonePreviousDay: vi.fn(),
  copyPreviousDay: vi.fn(),
  copyDayToToday: vi.fn(),
  cloneDayToToday: vi.fn(),
}));
vi.mock("./portions", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./portions")>()),
  fetchPortions: vi.fn(async () => []),
  portionGrams: vi.fn(() => 0),
  portionLabel: vi.fn(() => "serving"),
}));
vi.mock("next/navigation", () => ({
  useRouter: () => ({ refresh: vi.fn(), push: vi.fn(), replace: vi.fn() }),
  useSearchParams: () => new URLSearchParams(),
}));
// Keeps @sentry/nextjs out of jsdom (see DeleteMealButton.test.tsx).
vi.mock("../settings/actions", () => ({
  setSetting: vi.fn(async () => ({ ok: true })),
}));

import { DiaryMealsBoard } from "./DragDrop";
import { updateDiaryEntryServing, reorderMealEntries, reorderDailyMeals } from "./actions";

const MACROS = { kcal: 89, protein: 1, carbs: 23, fat: 0 };

function Board() {
  return (
    <DiaryMealsBoard
      date="2026-05-23"
      allMeals={["Lunch"]}
      meals={[
        {
          meal: "Lunch",
          mealMacros: MACROS,
          entries: [
            {
              id: "e1",
              foodId: 173944,
              foodDescription: "Bananas, raw",
              foodBrand: null,
              servingQty: 100,
              servingUnit: "g",
              gramWeight: 100,
              macros: MACROS,
            },
          ],
        },
      ]}
    />
  );
}

async function openEditor() {
  const user = userEvent.setup();
  render(<Board />);
  const row = screen.getByRole("button", { name: /^bananas, raw/i });
  await user.click(row);
  return { user, row };
}

describe("diary entry editor", () => {
  it("is a modal dialog named after the food", async () => {
    await openEditor();
    expect(screen.getByRole("dialog", { name: "Bananas, raw" })).toHaveAttribute(
      "aria-modal",
      "true",
    );
  });

  it("keeps Tab inside the dialog", async () => {
    const { user } = await openEditor();
    const qty = screen.getByRole("spinbutton");
    const del = screen.getByRole("button", { name: "Delete" });

    await user.tab();
    expect(qty).toHaveFocus();
    await user.tab({ shift: true });
    expect(del).toHaveFocus();
    await user.tab();
    expect(qty).toHaveFocus();
  });

  it("closes on Escape and gives focus back to the row", async () => {
    const { user, row } = await openEditor();
    await user.tab();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(row).toHaveFocus();
  });

  it("Escape in the open unit list closes only the list", async () => {
    const { user } = await openEditor();
    await user.click(screen.getByRole("button", { name: /grams/ }));
    expect(screen.getByRole("listbox")).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    expect(screen.getByRole("dialog", { name: "Bananas, raw" })).toBeInTheDocument();
  });
});

const empty = { kcal: 0, protein: 0, carbs: 0, fat: 0 };
const toast = {
  id: "e2", foodId: -5, foodDescription: "Toast", foodBrand: "Bakehouse",
  servingQty: 2, servingUnit: "1 slice", gramWeight: 70, macros: MACROS,
};
function Meals() {
  return <DiaryMealsBoard date="2026-05-23" allMeals={["Lunch", "Tea"]} meals={[
    { meal: "Lunch", mealMacros: MACROS, entries: [toast] },
    { meal: "Tea", mealMacros: empty, entries: [] },
  ]} />;
}

describe("meal cards", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(updateDiaryEntryServing).mockResolvedValue({ ok: true });
    vi.mocked(reorderMealEntries).mockResolvedValue({ ok: true });
    vi.mocked(reorderDailyMeals).mockResolvedValue({ ok: true });
  });

  it("hydrates the server markup and labels macro grams and energy shares", () => {
    const host = document.createElement("div");
    document.body.appendChild(host);
    host.innerHTML = renderToString(<Meals />);
    const errors = vi.spyOn(console, "error");
    try {
      render(<Meals />, { hydrate: true, container: host });
      const split = screen.getByRole("group", { name: "Macro split for Lunch" });
      expect(split).toHaveTextContent("Protein 1 g (4%)");
      expect(split).toHaveTextContent("Carbs 23 g (96%)");
      expect(screen.queryByRole("group", { name: "Macro split for Tea" })).toBeNull();
      const row = screen.getByRole("button", { name: /^Toast/ });
      expect(row).toHaveAccessibleName(/89 kcal, 1 g protein, 23 g carbs, 0 g fat/);
      expect(screen.getByRole("button", { name: "Add food to Tea" })).toBeVisible();
      expect(errors).not.toHaveBeenCalled();
    } finally {
      errors.mockRestore();
    }
  });

  it("edits a serving in place with a mixed fraction and one write on Enter", async () => {
    const user = userEvent.setup();
    render(<Meals />);
    expect(screen.getByRole("button", { name: /^Toast/ })).toHaveAttribute("data-grams", "false");
    const amount = screen.getByRole("button", { name: /^Amount of Toast/ });
    expect(amount).toHaveTextContent("2 × 1 slice · 70 g");
    await user.click(amount);
    await user.keyboard("1 1/2{Enter}");
    await waitFor(() => expect(updateDiaryEntryServing).toHaveBeenCalledTimes(1));
    expect(updateDiaryEntryServing).toHaveBeenCalledWith({
      id: "e2", serving_qty: 1.5, serving_unit: "1 slice", gram_weight: 52.5,
    });
    expect(amount).toHaveFocus();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("saves a sub-gram decimal comma on blur", async () => {
    const user = userEvent.setup();
    render(<Board />);
    expect(screen.getByRole("button", { name: /^Bananas/i })).toHaveAttribute("data-grams", "true");
    await user.click(screen.getByRole("button", { name: /^Amount of Bananas/ }));
    await user.keyboard("0,25{Tab}");
    await waitFor(() => expect(updateDiaryEntryServing).toHaveBeenCalledWith({
      id: "e1", serving_qty: 0.25, serving_unit: "g", gram_weight: 0.25,
    }));
  });

  it("rejects invalid quantities and returns focus on Escape without saving", async () => {
    const user = userEvent.setup();
    render(<Meals />);
    const amount = screen.getByRole("button", { name: /^Amount of Toast/ });
    await user.click(amount);
    const field = screen.getByRole("textbox", { name: "Amount of Toast" });
    for (const value of ["0", "-1", "1/0", "1 cup", "3000"]) {
      await user.clear(field);
      await user.keyboard(value + "{Enter}");
      expect(field).toBeInvalid();
    }
    await user.clear(field);
    await user.keyboard("3{Escape}");
    expect(amount).toHaveFocus();
    expect(updateDiaryEntryServing).not.toHaveBeenCalled();
  });

  it("preserves the draft when a serving write is refused", async () => {
    vi.mocked(updateDiaryEntryServing).mockResolvedValueOnce({ error: "Couldn’t save." });
    const user = userEvent.setup();
    render(<Meals />);
    await user.click(screen.getByRole("button", { name: /^Amount of Toast/ }));
    await user.keyboard("3{Enter}");
    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn’t save.");
    expect(screen.getByRole("textbox", { name: "Amount of Toast" })).toHaveValue("3");
  });

  it("moves an entry across meals with Alt+arrows and updates both summaries", async () => {
    const user = userEvent.setup();
    render(<Meals />);
    screen.getByRole("button", { name: /^Toast/ }).focus();
    await user.keyboard("{Alt>}{ArrowDown}{/Alt}");
    expect(reorderMealEntries).toHaveBeenCalledWith({ orders: { Lunch: [], Tea: ["e2"] } });
    const tea = within(screen.getByRole("region", { name: "Tea" }));
    expect(tea.getByRole("button", { name: /^Toast/ })).toHaveFocus();
    expect(tea.getByRole("group", { name: "Macro split for Tea" })).toBeVisible();
    expect(screen.queryByRole("group", { name: "Macro split for Lunch" })).toBeNull();
  });

  it("moves a whole meal from its handle without writing food rows", async () => {
    const user = userEvent.setup();
    render(<Meals />);
    screen.getByRole("button", { name: "Move meal Lunch" }).focus();
    await user.keyboard("{Alt>}{ArrowDown}{/Alt}");
    expect(reorderDailyMeals).toHaveBeenCalledWith({ date: "2026-05-23", orderedMealNames: ["Tea", "Lunch"] });
    expect(reorderMealEntries).not.toHaveBeenCalled();
  });
});
