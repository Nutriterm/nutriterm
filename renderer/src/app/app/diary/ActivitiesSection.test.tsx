// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

const {
  deleteActivityMock,
  addActivityMock,
  routerRefreshMock,
} = vi.hoisted(() => ({
  deleteActivityMock: vi.fn(),
  addActivityMock: vi.fn(),
  routerRefreshMock: vi.fn(),
}));

vi.mock("./actions", () => ({
  addActivity: addActivityMock,
  deleteActivity: deleteActivityMock,
  deleteDiaryEntry: vi.fn(),
  updateDiaryEntryServing: vi.fn(),
  moveDiaryEntry: vi.fn(),
  reorderEntry: vi.fn(),
  setWaterTotal: vi.fn(),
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
  searchActivityCatalog: vi.fn(async () => []),
  getRecentCatalogActivities: vi.fn(async () => []),
}));

vi.mock("./portions", () => ({
  fetchPortions: vi.fn(),
  portionGrams: vi.fn(),
}));

vi.mock("next/navigation", () => ({
  useRouter: () => ({ refresh: routerRefreshMock }),
}));

import { ActivitiesSection } from "./ActivitiesSection";
import type { ActivityEntry } from "@/lib/db/diary";

const sampleCustom: ActivityEntry = {
  id: "a1",
  date: "2026-05-07",
  name: "Walk",
  kcal: 100,
  included: true,
  activity_catalog_id: null,
  duration_minutes: null,
};

const sampleCatalog: ActivityEntry = {
  id: "a2",
  date: "2026-05-07",
  name: "Running, 6 mph",
  kcal: 343,
  included: true,
  activity_catalog_id: 4,
  duration_minutes: 30,
};

beforeEach(() => {
  deleteActivityMock.mockReset().mockResolvedValue({ ok: true });
  addActivityMock.mockReset().mockResolvedValue({ ok: true });
  routerRefreshMock.mockReset();
});

describe("ActivitiesSection — initial render", () => {
  it("always shows the Activities header even when initial is empty", () => {
    // Bug fix anchor: previously the entire section was gated on
    // `(activities.length > 0 || entries.length > 0)`, so a fresh day
    // with no food had no add affordance at all.
    render(
      <ActivitiesSection date="2026-05-07" initial={[]} weightKg={70} />,
    );
    // Heading-2 is the "Activities" label; the button "Search activities"
    // matches /Activities/i too, so target the heading by role.
    expect(
      screen.getByRole("heading", { name: /^Activities$/i }),
    ).toBeInTheDocument();
    expect(screen.queryByText(/kcal/)).not.toBeInTheDocument();
  });

  it("renders rows from the initial prop with their kcal", () => {
    render(
      <ActivitiesSection
        date="2026-05-07"
        initial={[sampleCustom, sampleCatalog]}
        weightKg={70}
      />,
    );
    expect(screen.getByText("Walk")).toBeInTheDocument();
    expect(screen.getByText("Running, 6 mph")).toBeInTheDocument();
    expect(screen.getByText("100 kcal")).toBeInTheDocument();
    expect(screen.getByText("343 kcal")).toBeInTheDocument();
    expect(screen.getByText("+443 kcal")).toBeVisible();
  });

  it("shows '(N min)' next to catalog-linked rows only", () => {
    render(
      <ActivitiesSection
        date="2026-05-07"
        initial={[sampleCustom, sampleCatalog]}
        weightKg={70}
      />,
    );
    expect(screen.getByText(/\(30 min\)/)).toBeInTheDocument();
    // The custom row has duration_minutes = null → no '(N min)' badge.
    expect(screen.queryByText(/\(\d+ min\)/)).toHaveTextContent("(30 min)");
  });

  it("keeps excluded calories visible without adding them to the header", () => {
    render(
      <ActivitiesSection
        date="2026-05-07"
        initial={[sampleCatalog, { ...sampleCustom, included: false }]}
        weightKg={70}
      />,
    );
    expect(screen.getByText("Excluded").closest("li")).toHaveTextContent("100 kcal");
    expect(screen.getByText("Counted").closest("li")).toHaveTextContent("343 kcal");
    expect(screen.getByText("+343 kcal")).toBeVisible();
    expect(screen.queryByText("+443 kcal")).toBeNull();
  });

  it("renders both QuickActivityAdd entry points (search + custom)", () => {
    render(
      <ActivitiesSection date="2026-05-07" initial={[]} weightKg={70} />,
    );
    expect(
      screen.getByRole("button", { name: /Search activities/i }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /^\+ Custom$/i }),
    ).toBeInTheDocument();
  });
});

describe("ActivitiesSection — delete flow", () => {
  it("calls deleteActivity with the row's id when its delete button is tapped", async () => {
    const user = userEvent.setup();
    render(
      <ActivitiesSection
        date="2026-05-07"
        initial={[sampleCustom]}
        weightKg={70}
      />,
    );
    const deleteBtn = screen.getByRole("button", { name: "Delete activity: Walk" });
    await user.click(deleteBtn);
    await waitFor(() => {
      expect(deleteActivityMock).toHaveBeenCalledWith("a1");
    });
    // Refresh fires after the server resolves so the optimistic
    // state gets reconciled with whatever Supabase wrote.
    expect(routerRefreshMock).toHaveBeenCalled();
  });
});

describe("ActivitiesSection — custom add flow", () => {
  it("calls addActivity with the typed name + kcal payload", async () => {
    const user = userEvent.setup();
    render(
      <ActivitiesSection date="2026-05-07" initial={[]} weightKg={70} />,
    );
    await user.click(screen.getByRole("button", { name: /^\+ Custom$/i }));
    await user.type(screen.getByLabelText("Activity name"), "Yoga");
    await user.type(screen.getByLabelText("Energy (kcal)"), "120");
    await user.click(screen.getByRole("button", { name: "Add to diary" }));
    await waitFor(() => {
      expect(addActivityMock).toHaveBeenCalledWith({
        date: "2026-05-07",
        name: "Yoga",
        kcal: 120,
        included: true,
      });
    });
    expect(routerRefreshMock).toHaveBeenCalled();
  });

  it("ignores empty submissions (defensive)", async () => {
    const user = userEvent.setup();
    render(
      <ActivitiesSection date="2026-05-07" initial={[]} weightKg={70} />,
    );
    await user.click(screen.getByRole("button", { name: /^\+ Custom$/i }));
    await user.click(screen.getByRole("button", { name: "Add to diary" }));
    expect(addActivityMock).not.toHaveBeenCalled();
  });
});

describe("ActivitiesSection — optimistic visibility (during pending transition)", () => {
  it("hides the deleted row while the server call is in flight", async () => {
    // Hold the resolution so the optimistic state stays visible long
    // enough for a synchronous assertion.
    let resolveDelete: (v: { ok: boolean }) => void = () => {};
    deleteActivityMock.mockImplementation(
      () =>
        new Promise<{ ok: boolean }>((res) => {
          resolveDelete = res;
        }),
    );
    const user = userEvent.setup();
    render(
      <ActivitiesSection
        date="2026-05-07"
        initial={[sampleCustom, sampleCatalog]}
        weightKg={70}
      />,
    );
    await user.click(screen.getByRole("button", { name: "Delete activity: Walk" }));
    // While pending: the optimistic dispatch removed "Walk" from the
    // rendered list. "Running" stays.
    await waitFor(() => {
      expect(screen.queryByText("Walk")).not.toBeInTheDocument();
    });
    expect(screen.getByText("Running, 6 mph")).toBeInTheDocument();
    expect(screen.getByText("+343 kcal")).toBeVisible();
    // Let the server "complete" so React tears down the transition
    // cleanly before the test moves on.
    await act(async () => resolveDelete({ ok: true }));
  });

  it("shows the added row while the server call is in flight", async () => {
    let resolveAdd: (v: { ok: boolean }) => void = () => {};
    addActivityMock.mockImplementation(
      () =>
        new Promise<{ ok: boolean }>((res) => {
          resolveAdd = res;
        }),
    );
    const user = userEvent.setup();
    render(
      <ActivitiesSection date="2026-05-07" initial={[]} weightKg={70} />,
    );
    await user.click(screen.getByRole("button", { name: /^\+ Custom$/i }));
    await user.type(screen.getByLabelText("Activity name"), "Yoga");
    await user.type(screen.getByLabelText("Energy (kcal)"), "120");
    await user.click(screen.getByRole("button", { name: "Add to diary" }));
    await waitFor(() => {
      expect(screen.getByText("Yoga")).toBeInTheDocument();
    });
    await act(async () => resolveAdd({ ok: true }));
  });
});
