// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

const { addActivityMock, routerRefreshMock } = vi.hoisted(() => ({
  addActivityMock: vi.fn(),
  routerRefreshMock: vi.fn(),
}));

vi.mock("./actions", () => ({
  // Only addActivity is touched by QuickActivityAdd; the rest are
  // imported by sibling components in the same module and need
  // stubs so the import doesn't fail.
  addActivity: addActivityMock,
  deleteDiaryEntry: vi.fn(),
  updateDiaryEntryServing: vi.fn(),
  moveDiaryEntry: vi.fn(),
  reorderEntry: vi.fn(),
  setWaterTotal: vi.fn(),
  deleteActivity: vi.fn(),
  logWeight: vi.fn(),
  logBodyFat: vi.fn(),
  logSleep: vi.fn(),
  deleteWeight: vi.fn(),
  deleteBodyFat: vi.fn(),
  deleteSleep: vi.fn(),
  saveNote: vi.fn(),
  clonePreviousDay: vi.fn(),
  copyDayToToday: vi.fn(),
  clearDay: vi.fn(),
  addDailyMeal: vi.fn(),
}));
vi.mock("../settings/actions", () => ({
  setSetting: vi.fn(),
}));
vi.mock("./FoodSearchModal", () => ({
  FoodSearchModal: () => null,
  UnitPicker: () => null,
}));
vi.mock("./activity-catalog-actions", () => ({
  searchActivityCatalog: vi.fn(async () => [
    { id: 1, name: "Rowing, moderate", category: "water", met: 7, intensity: "vigorous" },
  ]),
  getRecentCatalogActivities: vi.fn(async () => []),
}));
vi.mock("./portions", () => ({
  fetchPortions: vi.fn(),
  portionGrams: vi.fn(),
}));
vi.mock("next/navigation", () => ({
  useRouter: () => ({ refresh: routerRefreshMock }),
}));

import { AddToMealButton, QuickActivityAdd } from "./DiaryActions";

beforeEach(() => {
  addActivityMock.mockReset().mockResolvedValue({ ok: true });
  routerRefreshMock.mockReset();
});

describe("QuickActivityAdd — closed state", () => {
  it("shows two entry points: Search activities + Custom", () => {
    render(<QuickActivityAdd date="2026-05-07" weightKg={70} />);
    expect(
      screen.getByRole("button", { name: /Search activities/i }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /^\+ Custom$/i }),
    ).toBeInTheDocument();
  });
});

describe("QuickActivityAdd — search mode", () => {
  it("opens the ActivitySearchModal when 'Search activities' is clicked", async () => {
    const user = userEvent.setup();
    render(<QuickActivityAdd date="2026-05-07" weightKg={70} />);
    await user.click(screen.getByRole("button", { name: /Search activities/i }));
    expect(screen.getByRole("dialog", { name: "Add Activity" })).toBeInTheDocument();
  });

  it("keeps 'Search activities' on the page under the modal", async () => {
    // The modal hands focus back to the button that opened it, which
    // only works if that button is still there when it closes.
    const user = userEvent.setup();
    render(<QuickActivityAdd date="2026-05-07" weightKg={70} />);
    const opener = screen.getByRole("button", { name: /Search activities/i });
    await user.click(opener);
    expect(screen.getByRole("dialog", { name: "Add Activity" })).toBeInTheDocument();
    expect(opener).toBeInTheDocument();
  });

  it("returns to closed state when the modal closes", async () => {
    const user = userEvent.setup();
    render(<QuickActivityAdd date="2026-05-07" weightKg={70} />);
    const opener = screen.getByRole("button", { name: /Search activities/i });
    await user.click(opener);
    await user.click(screen.getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(opener).toHaveFocus();
  });
});

describe("QuickActivityAdd — custom mode", () => {
  it("opens the name+kcal form when 'Custom' is clicked", async () => {
    const user = userEvent.setup();
    render(<QuickActivityAdd date="2026-05-07" weightKg={70} />);
    await user.click(screen.getByRole("button", { name: /^\+ Custom$/i }));
    const dialog = within(screen.getByRole("dialog", { name: "Custom Activity" }));
    expect(dialog.getByRole("textbox", { name: "Activity name" })).toHaveFocus();
    expect(dialog.getByRole("spinbutton", { name: "Energy (kcal)" })).toBeInTheDocument();
  });

  it("calls addActivity with the typed values and refreshes", async () => {
    const user = userEvent.setup();
    render(<QuickActivityAdd date="2026-05-07" weightKg={70} />);
    await user.click(screen.getByRole("button", { name: /^\+ Custom$/i }));
    await user.type(
      screen.getByLabelText("Activity name"),
      "Yoga session",
    );
    await user.type(screen.getByLabelText("Energy (kcal)"), "120");
    await user.click(screen.getByRole("button", { name: "Add to diary" }));

    expect(addActivityMock).toHaveBeenCalledWith({
      date: "2026-05-07",
      name: "Yoga session",
      kcal: 120,
      included: true,
    });
    // Custom flow returns to closed state on success.
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(routerRefreshMock).toHaveBeenCalled();
  });

  it("shows a refused add and keeps the form, instead of looking saved", async () => {
    const alertSpy = vi.spyOn(window, "alert").mockImplementation(() => {});
    addActivityMock.mockResolvedValue({ error: "Daily limit reached." });
    const user = userEvent.setup();
    render(<QuickActivityAdd date="2026-05-07" weightKg={70} />);
    await user.click(screen.getByRole("button", { name: /^\+ Custom$/i }));
    await user.type(screen.getByLabelText("Activity name"), "Yoga session");
    await user.type(screen.getByLabelText("Energy (kcal)"), "120");
    await user.click(screen.getByRole("button", { name: "Add to diary" }));

    expect(alertSpy).toHaveBeenCalledWith("Daily limit reached.");
    expect(screen.getByLabelText("Activity name")).toHaveValue("Yoga session");
    // The refresh drops the optimistic row.
    expect(routerRefreshMock).toHaveBeenCalled();
    alertSpy.mockRestore();
  });

  it("ignores empty name or empty kcal (defensive)", async () => {
    const user = userEvent.setup();
    render(<QuickActivityAdd date="2026-05-07" weightKg={70} />);
    await user.click(screen.getByRole("button", { name: /^\+ Custom$/i }));
    await user.click(screen.getByRole("button", { name: "Add to diary" }));
    expect(addActivityMock).not.toHaveBeenCalled();
  });

  it("Cancel returns to closed state without saving", async () => {
    const user = userEvent.setup();
    render(<QuickActivityAdd date="2026-05-07" weightKg={70} />);
    await user.click(screen.getByRole("button", { name: /^\+ Custom$/i }));
    await user.type(
      screen.getByLabelText("Activity name"),
      "Discarded",
    );
    await user.click(screen.getByRole("button", { name: /Cancel/i }));
    expect(addActivityMock).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
    // What was typed is still there the next time.
    await user.click(screen.getByRole("button", { name: /^\+ Custom$/i }));
    expect(screen.getByLabelText("Activity name")).toHaveValue("Discarded");
  });

  it("takes along what was searched for, and goes back to it", async () => {
    const user = userEvent.setup();
    render(<QuickActivityAdd date="2026-05-07" weightKg={70} />);
    await user.click(screen.getByRole("button", { name: /Search activities/i }));
    await screen.findByText("Rowing, moderate");
    await user.type(screen.getByRole("textbox", { name: "Search activities" }), " Snow shovelling{Enter}");
    // Nothing matches, so Enter goes on to an activity of one's own.
    expect(screen.getByLabelText("Activity name")).toHaveValue("Snow shovelling");
    expect(screen.getByLabelText("Energy (kcal)")).toHaveFocus();
    await user.type(screen.getByLabelText("Energy (kcal)"), "180");
    await user.type(screen.getByLabelText("Activity name"), " at home");
    await user.click(screen.getByRole("button", { name: "Back" }));
    expect(screen.getByRole("textbox", { name: "Search activities" })).toHaveValue(" Snow shovelling");
    expect(addActivityMock).not.toHaveBeenCalled();
    // The same search doesn't undo what was changed after it.
    await user.click(screen.getByRole("button", { name: "Custom activity" }));
    expect(screen.getByLabelText("Activity name")).toHaveValue("Snow shovelling at home");
    await user.click(screen.getByRole("button", { name: "Add to diary" }));
    expect(addActivityMock).toHaveBeenCalledExactlyOnceWith({
      date: "2026-05-07", name: "Snow shovelling at home", kcal: 180, included: true,
    });
  });
});

describe("AddToMealButton", () => {
  it("says which meal it adds to, not just '+'", () => {
    render(
      <AddToMealButton date="2026-05-07" meals={["Breakfast", "Lunch"]} meal="Lunch" />,
    );
    expect(
      screen.getByRole("button", { name: "Add food to Lunch" }),
    ).toBeInTheDocument();
  });
});
