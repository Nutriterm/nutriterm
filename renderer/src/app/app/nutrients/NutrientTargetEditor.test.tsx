// @vitest-environment jsdom
//
// Tests for the two recently-added affordances on NutrientTargetEditor:
//   1. `hideTrigger` prop — mounts headless so the modal can listen
//      to events without rendering an "Edit targets" button (used on
//      the diary page so a sidebar click pops the modal in place
//      instead of routing).
//   2. `?edit=<id>` URL param — opens the editor pre-filtered to that
//      nutrient, then strips the param from the URL.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

const { routerReplaceMock, routerRefreshMock, useSearchParamsMock } = vi.hoisted(() => ({
  routerReplaceMock: vi.fn(),
  routerRefreshMock: vi.fn(),
  useSearchParamsMock: vi.fn(),
}));

vi.mock("next/navigation", () => ({
  useRouter: () => ({
    replace: routerReplaceMock,
    refresh: routerRefreshMock,
    push: vi.fn(),
  }),
  useSearchParams: useSearchParamsMock,
}));

vi.mock("./actions", () => ({
  updateNutrientTarget: vi.fn(),
  resetAllNutrientTargets: vi.fn(),
}));

import { updateNutrientTarget } from "./actions";
import {
  NutrientTargetEditor,
  dispatchOpenNutrientTargetEditor,
} from "./NutrientTargetEditor";

const SAMPLE_NUTRIENTS = [
  {
    id: "1003",
    name: "Protein",
    unit: "g",
    defaultRda: 50,
    defaultUl: null,
    currentRda: 50,
    currentUl: null,
    section: "summary",
  },
  {
    id: "1079",
    name: "Fiber",
    unit: "g",
    defaultRda: 28,
    defaultUl: null,
    currentRda: 28,
    currentUl: null,
    section: "carbs",
  },
];

beforeEach(() => {
  routerReplaceMock.mockReset();
  routerRefreshMock.mockReset();
  useSearchParamsMock.mockReset();
  // Default: no ?edit= param.
  useSearchParamsMock.mockReturnValue(new URLSearchParams());
});

afterEach(() => {
  vi.clearAllMocks();
});

describe("NutrientTargetEditor — hideTrigger prop", () => {
  it("renders the 'Edit targets' button by default (hideTrigger off)", () => {
    render(<NutrientTargetEditor nutrients={SAMPLE_NUTRIENTS} />);
    expect(screen.getByRole("button", { name: /edit targets/i })).toBeTruthy();
  });

  it("renders nothing when hideTrigger is true and the editor is closed", () => {
    // The diary page mounts the editor headless so a sidebar click
    // can dispatch the open event without there being a visible
    // trigger button (would clutter the diary UI). The modal listener
    // still wires up the event — verified separately below.
    const { container } = render(
      <NutrientTargetEditor nutrients={SAMPLE_NUTRIENTS} hideTrigger />,
    );
    expect(container.textContent).toBe("");
    expect(screen.queryByRole("button", { name: /edit targets/i })).toBeNull();
  });
});

describe("NutrientTargetEditor — ?edit=<id> URL param", () => {
  it("opens the editor + seeds the filter when ?edit=<known nutrient id> is present", () => {
    useSearchParamsMock.mockReturnValue(new URLSearchParams("edit=1079"));
    render(<NutrientTargetEditor nutrients={SAMPLE_NUTRIENTS} />);
    // Modal opened — Reset all + filter input visible.
    expect(screen.getByRole("button", { name: /reset all/i })).toBeTruthy();
    // Filter is seeded with the nutrient's display name.
    const filter = screen.getByRole("textbox", { name: "Filter nutrients" }) as HTMLInputElement;
    expect(filter.value).toBe("Fiber");
  });

  it("strips the ?edit param from the URL after opening so refresh doesn't re-fire", () => {
    useSearchParamsMock.mockReturnValue(
      new URLSearchParams("edit=1079&other=keep"),
    );
    render(<NutrientTargetEditor nutrients={SAMPLE_NUTRIENTS} />);
    expect(routerReplaceMock).toHaveBeenCalled();
    const replacedTo = routerReplaceMock.mock.calls[0][0] as string;
    // `edit` removed; `other` preserved.
    expect(replacedTo).not.toContain("edit=");
    expect(replacedTo).toContain("other=keep");
  });

  it("does nothing when ?edit refers to an unknown nutrient id (filter stays empty, editor still opens)", () => {
    useSearchParamsMock.mockReturnValue(new URLSearchParams("edit=99999"));
    render(<NutrientTargetEditor nutrients={SAMPLE_NUTRIENTS} />);
    // Editor still opens — but with an empty filter (so the user
    // sees the full list instead of nothing).
    const filter = screen.getByRole("textbox", { name: "Filter nutrients" }) as HTMLInputElement;
    expect(filter.value).toBe("");
  });

  it("doesn't open or replace URL when ?edit is absent", () => {
    useSearchParamsMock.mockReturnValue(new URLSearchParams());
    render(<NutrientTargetEditor nutrients={SAMPLE_NUTRIENTS} hideTrigger />);
    // hideTrigger + closed = nothing rendered.
    expect(screen.queryByRole("button", { name: /reset all/i })).toBeNull();
    expect(routerReplaceMock).not.toHaveBeenCalled();
  });
});

describe("NutrientTargetEditor — as a modal dialog", () => {
  it("is named by its heading and keeps Tab inside", async () => {
    const user = userEvent.setup();
    render(<NutrientTargetEditor nutrients={SAMPLE_NUTRIENTS} />);
    await user.click(screen.getByRole("button", { name: /edit targets/i }));
    expect(
      screen.getByRole("dialog", { name: "Custom Nutrient Targets" }),
    ).toHaveAttribute("aria-modal", "true");

    // First control is Close, last is Done.
    const first = screen.getByRole("button", { name: "Close" });
    const last = screen.getByRole("button", { name: "Done" });
    await user.tab();
    expect(first).toHaveFocus();
    await user.tab({ shift: true });
    expect(last).toHaveFocus();
    await user.tab();
    expect(first).toHaveFocus();
  });

  it("closes on Escape and gives focus back to Edit targets", async () => {
    const user = userEvent.setup();
    render(<NutrientTargetEditor nutrients={SAMPLE_NUTRIENTS} />);
    const trigger = screen.getByRole("button", { name: /edit targets/i });
    await user.click(trigger);
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();
  });

  it("opened from a nutrient row, the close button gives focus back to that row", async () => {
    const user = userEvent.setup();
    render(
      <>
        <button
          type="button"
          onClick={() => dispatchOpenNutrientTargetEditor({ nutrientId: "1079" })}
        >
          Fiber row
        </button>
        <NutrientTargetEditor nutrients={SAMPLE_NUTRIENTS} hideTrigger />
      </>,
    );
    const row = screen.getByRole("button", { name: "Fiber row" });
    await user.click(row);
    expect(screen.getByRole("textbox", { name: "Filter nutrients" })).toHaveValue("Fiber");
    expect(screen.getByRole("spinbutton", { name: /^Daily target for Fiber/ })).toBeVisible();
    expect(screen.getByRole("spinbutton", { name: /^Upper limit for Fiber/ })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(row).toHaveFocus();
  });
});

describe("NutrientTargetEditor — short numbers", () => {
  const exact = 25.666666666666668;
  const FAT = {
    id: "1258", name: "Saturated", unit: "g", section: "fats",
    defaultRda: exact, defaultUl: exact, currentRda: exact, currentUl: 0.0042,
  };

  it("shows two decimals, the whole number in a focused field, and saves neither", async () => {
    const user = userEvent.setup();
    render(<NutrientTargetEditor nutrients={[FAT]} />);
    await user.click(screen.getByRole("button", { name: /edit targets/i }));
    const target = screen.getByRole("spinbutton", { name: "Daily target for Saturated (g)" });
    const limit = screen.getByRole("spinbutton", { name: "Upper limit for Saturated (g)" });
    expect(target).toHaveValue("25.67");
    expect(target).toHaveAttribute("title", "RDA · default 25.67");
    expect(limit).toHaveValue("0.0042");
    await user.click(target);
    expect(target).toHaveValue("25.666666666666668");
    await user.keyboard("{Enter}");
    await user.click(limit);
    expect(target).toHaveValue("25.67");
    await user.click(screen.getByRole("button", { name: "Done" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(updateNutrientTarget).not.toHaveBeenCalled();
  });

  it("saves a number typed over it as it was typed", async () => {
    vi.mocked(updateNutrientTarget).mockResolvedValue({ ok: true } as never);
    const user = userEvent.setup();
    render(<NutrientTargetEditor nutrients={[FAT]} />);
    await user.click(screen.getByRole("button", { name: /edit targets/i }));
    const target = screen.getByRole("spinbutton", { name: /^Daily target/ });
    await user.clear(target);
    await user.type(target, "20.125{Enter}");
    expect(updateNutrientTarget).toHaveBeenCalledExactlyOnceWith({ nutrient_id: "1258", rda: 20.125 });
  });
});

describe("NutrientTargetEditor — finding a target", () => {
  const names = () => screen.queryAllByRole("spinbutton", { name: /^Daily target/ })
    .map(field => field.getAttribute("aria-label"));
  const FIBER = "Daily target for Fiber (g)", PROTEIN = "Daily target for Protein (g)";

  it("by group, by name and by whether it was edited", async () => {
    const user = userEvent.setup();
    const nutrients = [{ ...SAMPLE_NUTRIENTS[0], currentRda: 90 }, SAMPLE_NUTRIENTS[1]];
    const { rerender } = render(<NutrientTargetEditor nutrients={nutrients} />);
    await user.click(screen.getByRole("button", { name: /edit targets/i }));
    expect(names()).toEqual([PROTEIN, FIBER]);
    await user.selectOptions(screen.getByRole("combobox", { name: "Nutrient group" }), "Carbs");
    expect(names()).toEqual([FIBER]);
    await user.click(screen.getByRole("button", { name: "Edited 1" }));
    expect(names()).toEqual([]);
    expect(screen.getByText("No edited targets here")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(names()).toEqual([PROTEIN, FIBER]);
    await user.type(screen.getByRole("textbox", { name: "Filter nutrients" }), "FIB");
    expect(names()).toEqual([FIBER]);
    await user.click(screen.getByRole("button", { name: "Clear search" }));
    // One that goes back to its default stays until Edited is chosen again.
    await user.click(screen.getByRole("button", { name: "Edited 1" }));
    expect(names()).toEqual([PROTEIN]);
    rerender(<NutrientTargetEditor nutrients={SAMPLE_NUTRIENTS} />);
    expect(names()).toEqual([PROTEIN]);
    await user.click(screen.getByRole("button", { name: "Edited" }));
    await user.click(screen.getByRole("button", { name: "Edited" }));
    expect(names()).toEqual([]);
  });
});
