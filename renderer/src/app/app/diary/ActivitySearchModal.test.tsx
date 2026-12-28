// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

const {
  searchMock,
  recentMock,
  addMock,
  routerRefreshMock,
} = vi.hoisted(() => ({
  searchMock: vi.fn(),
  recentMock: vi.fn(),
  addMock: vi.fn(),
  routerRefreshMock: vi.fn(),
}));

vi.mock("./activity-catalog-actions", () => ({
  searchActivityCatalog: searchMock,
  getRecentCatalogActivities: recentMock,
  addActivityFromCatalog: addMock,
}));

vi.mock("next/navigation", () => ({
  useRouter: () => ({ refresh: routerRefreshMock }),
}));

import { ActivitySearchModal as Modal } from "./ActivitySearchModal";

const running = {
  id: 1,
  name: "Running, 6 mph (10 min/mile)",
  category: "running",
  met: 9.8,
  intensity: "vigorous" as const,
};
const cycling = {
  id: 2,
  name: "Cycling, moderate, 12–13.9 mph",
  category: "cycling",
  met: 8.0,
  intensity: "vigorous" as const,
};

const weights = { id: 3, name: "Weight lifting, light", category: "strength", met: 3.5, intensity: "moderate" as const };

type Props = { date: string; weightKg: number | null; onClose: () => void };
function ActivitySearchModal(props: Props) {
  return <Modal {...props} draft={{ name: "", kcal: "" }} onDraft={() => {}} />;
}

beforeEach(() => {
  searchMock.mockReset().mockResolvedValue([cycling, running, weights]);
  recentMock.mockReset().mockResolvedValue([]);
  addMock.mockReset();
  routerRefreshMock.mockReset();
});

const open = (weightKg: number | null = 70) =>
  render(<ActivitySearchModal date="2026-05-07" weightKg={weightKg} onClose={() => {}} />);
const search = () => screen.getByRole("textbox", { name: "Search activities" });
const rows = () => within(screen.getByTestId("activity-results")).getAllByRole("button")
  .map(row => row.firstElementChild!.textContent);

describe("ActivitySearchModal — initial render", () => {
  it("renders the search input and a menu of all 16 categories", async () => {
    open();
    expect(screen.getByPlaceholderText("Search activities")).toHaveFocus();
    const menu = screen.getByRole("combobox", { name: "Activity category" });
    expect(menu).toHaveDisplayValue("All categories");
    expect(within(menu).getAllByRole("option")).toHaveLength(17);
    await screen.findByText(running.name);
  });

  it("starts with recent activities, and the rest one press away", async () => {
    recentMock.mockResolvedValue([running]);
    const user = userEvent.setup();
    open();
    expect(screen.getByRole("status")).toHaveTextContent("Loading recent activities…");
    expect(await screen.findByText(running.name)).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("Recent activities");
    expect(rows()).toEqual([running.name]);
    await user.click(screen.getByRole("button", { name: "Browse all" }));
    expect(screen.getByRole("status")).toHaveTextContent("3 activities");
    expect(rows()).toEqual([cycling.name, running.name, weights.name]);
  });

  it("starts with every activity when none is recent", async () => {
    open();
    expect(await screen.findByText("3 activities")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Browse all" })).toBeNull();
  });

  it("offers another try when the catalog can't be read", async () => {
    searchMock.mockRejectedValueOnce(new Error("Busy"));
    const user = userEvent.setup();
    open();
    expect(await screen.findByText("Couldn’t load activities")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText(running.name)).toBeInTheDocument();
  });
});

describe("ActivitySearchModal — search & filter", () => {
  it("asks for the whole catalog once and finds every typed word in any order", async () => {
    const user = userEvent.setup();
    open();
    await screen.findByText(running.name);
    await user.type(search(), "MPH running");
    expect(rows()).toEqual([running.name]);
    expect(screen.getByRole("status")).toHaveTextContent("1 activity");
    await user.click(screen.getByRole("button", { name: "Clear search" }));
    expect(rows()).toHaveLength(3);
    expect(searchMock).toHaveBeenCalledTimes(1);
  });

  it("shows one category, also of what was searched for", async () => {
    const user = userEvent.setup();
    open();
    await screen.findByText(running.name);
    await user.selectOptions(screen.getByRole("combobox"), "Cycling");
    expect(rows()).toEqual([cycling.name]);
    await user.type(search(), "running");
    expect(screen.getByRole("status")).toHaveTextContent("No matches for “running”");
    await user.click(screen.getByRole("button", { name: "Search all categories" }));
    expect(rows()).toEqual([running.name]);
  });

  it("shows how hard each one is", async () => {
    open();
    const row = (await screen.findByText(weights.name)).closest("button")!;
    expect(row).toHaveTextContent("Weight lifting, lightmoderateMET 3.5");
  });

  it("opens the first match on Enter, without adding it", async () => {
    const user = userEvent.setup();
    open();
    await screen.findByText(running.name);
    await user.type(search(), "light{Enter}");
    expect(screen.getByRole("dialog", { name: weights.name })).toBeInTheDocument();
    expect(screen.getByLabelText("Duration (minutes)")).toHaveFocus();
    expect(addMock).not.toHaveBeenCalled();
  });

  it("shows an empty-state when the search finds nothing", async () => {
    const user = userEvent.setup();
    open();
    await screen.findByText(running.name);
    await user.type(search(), "zzzz");
    expect(screen.getByRole("status")).toHaveTextContent("No matches for “zzzz”");
    await user.click(screen.getByRole("button", { name: "Add custom activity" }));
    expect(screen.getByRole("dialog", { name: "Custom Activity" })).toBeInTheDocument();
  });
});

describe("ActivitySearchModal — detail view + kcal preview", () => {
  it("opens the detail view when an activity is clicked", async () => {
    recentMock.mockResolvedValue([running]);
    const user = userEvent.setup();
    render(
      <ActivitySearchModal date="2026-05-07" weightKg={70} onClose={() => {}} />,
    );
    await user.click(await screen.findByText(running.name));
    // Detail view shows Duration label + kcal preview testid
    expect(screen.getByLabelText(/Duration \(minutes\)/i)).toBeInTheDocument();
    expect(screen.getByTestId("kcal-preview")).toBeInTheDocument();
  });

  it("computes kcal preview live from MET × weight × hours", async () => {
    recentMock.mockResolvedValue([running]);
    const user = userEvent.setup();
    render(
      <ActivitySearchModal date="2026-05-07" weightKg={70} onClose={() => {}} />,
    );
    await user.click(await screen.findByText(running.name));
    // Default duration 30 min: 9.8 × 70 × 0.5 = 343
    expect(screen.getByTestId("kcal-preview")).toHaveTextContent("343 kcal");

    const dur = screen.getByLabelText(/Duration \(minutes\)/i);
    await user.clear(dur);
    await user.type(dur, "60");
    // 9.8 × 70 × 1 = 686
    expect(screen.getByTestId("kcal-preview")).toHaveTextContent("686 kcal");
  });

  it("shows 'default 73 kg' when weight is null and includes a hint", async () => {
    recentMock.mockResolvedValue([running]);
    const user = userEvent.setup();
    render(
      <ActivitySearchModal date="2026-05-07" weightKg={null} onClose={() => {}} />,
    );
    await user.click(await screen.findByText(running.name));
    expect(screen.getByText(/73 kg \(default\)/)).toBeInTheDocument();
    expect(screen.getByText(/Log your weight/i)).toBeInTheDocument();
  });

  it("shows a dash and disables Save when duration is invalid", async () => {
    recentMock.mockResolvedValue([running]);
    const user = userEvent.setup();
    render(
      <ActivitySearchModal date="2026-05-07" weightKg={70} onClose={() => {}} />,
    );
    await user.click(await screen.findByText(running.name));
    const dur = screen.getByLabelText(/Duration \(minutes\)/i);
    await user.clear(dur);
    expect(screen.getByTestId("kcal-preview")).toHaveTextContent("—");
    expect(
      screen.getByRole("button", { name: /Add to diary/i }),
    ).toBeDisabled();
  });

  it("Back returns to the search view without saving", async () => {
    recentMock.mockResolvedValue([running]);
    const user = userEvent.setup();
    render(
      <ActivitySearchModal date="2026-05-07" weightKg={70} onClose={() => {}} />,
    );
    await user.click(await screen.findByText(running.name));
    await user.click(screen.getByRole("button", { name: /Back/i }));
    expect(screen.getByPlaceholderText(/Search activities/i)).toBeInTheDocument();
    expect(addMock).not.toHaveBeenCalled();
  });

  it("has a button for the usual durations", async () => {
    recentMock.mockResolvedValue([running]);
    addMock.mockResolvedValue({ ok: true });
    const user = userEvent.setup();
    open();
    await user.click(await screen.findByText(running.name));
    expect(screen.getByRole("button", { name: "30 min" })).toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: "45 min" }));
    // 9.8 × 70 × 0.75 = 514.5
    expect(screen.getByTestId("kcal-preview")).toHaveTextContent("515 kcal");
    await user.type(screen.getByLabelText("Duration (minutes)"), "{Enter}");
    expect(addMock).toHaveBeenCalledExactlyOnceWith({
      date: "2026-05-07", catalogId: running.id, durationMinutes: 45,
    });
  });
});

describe("ActivitySearchModal — submit", () => {
  it("calls addActivityFromCatalog and closes on success", async () => {
    recentMock.mockResolvedValue([running]);
    addMock.mockResolvedValue({ ok: true, kcal: 343, usedDefaultWeight: false });
    const onClose = vi.fn();
    const user = userEvent.setup();
    render(
      <ActivitySearchModal date="2026-05-07" weightKg={70} onClose={onClose} />,
    );
    await user.click(await screen.findByText(running.name));
    await user.click(screen.getByRole("button", { name: /Add to diary/i }));
    await waitFor(() => {
      expect(addMock).toHaveBeenCalledWith({
        date: "2026-05-07",
        catalogId: running.id,
        durationMinutes: 30,
      });
    });
    expect(routerRefreshMock).toHaveBeenCalled();
    expect(onClose).toHaveBeenCalled();
  });

  it("surfaces server errors inline and stays on the form", async () => {
    recentMock.mockResolvedValue([running]);
    addMock.mockResolvedValue({ ok: false, error: "Rate limited" });
    const onClose = vi.fn();
    const user = userEvent.setup();
    render(
      <ActivitySearchModal date="2026-05-07" weightKg={70} onClose={onClose} />,
    );
    await user.click(await screen.findByText(running.name));
    await user.click(screen.getByRole("button", { name: /Add to diary/i }));
    expect(await screen.findByRole("alert")).toHaveTextContent(/Rate limited/i);
    expect(onClose).not.toHaveBeenCalled();
  });

  it("Cancel from the search view closes without calling the server", async () => {
    const onClose = vi.fn();
    const user = userEvent.setup();
    render(
      <ActivitySearchModal date="2026-05-07" weightKg={70} onClose={onClose} />,
    );
    await user.click(screen.getByRole("button", { name: /Cancel/i }));
    expect(onClose).toHaveBeenCalled();
    expect(addMock).not.toHaveBeenCalled();
  });
});

describe("ActivitySearchModal — dialog semantics", () => {
  it("is a modal dialog named by its heading, with a labelled search box", async () => {
    render(
      <ActivitySearchModal date="2026-05-07" weightKg={70} onClose={() => {}} />,
    );
    expect(
      screen.getByRole("dialog", { name: "Add Activity" }),
    ).toHaveAttribute("aria-modal", "true");
    expect(
      screen.getByRole("textbox", { name: "Search activities" }),
    ).toHaveFocus();
    await screen.findByText(running.name);
  });
});

describe("ActivitySearchModal — Escape key", () => {
  // Users expect Escape to dismiss any pop-up. The modal previously
  // only closed via the backdrop click or the Cancel button.
  it("closes the modal when Escape is pressed", async () => {
    const onClose = vi.fn();
    const user = userEvent.setup();
    render(
      <ActivitySearchModal date="2026-05-07" weightKg={70} onClose={onClose} />,
    );
    await user.keyboard("{Escape}");
    expect(onClose).toHaveBeenCalled();
  });
});
