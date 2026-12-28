// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";

const { updateServingMock } = vi.hoisted(() => ({ updateServingMock: vi.fn() }));

vi.mock("./actions", () => ({
  updateDiaryEntryServing: updateServingMock,
  deleteDiaryEntry: vi.fn(),
  moveDiaryEntry: vi.fn(),
}));
vi.mock("next/navigation", () => ({
  useRouter: () => ({ refresh: vi.fn(), push: vi.fn(), replace: vi.fn() }),
  useSearchParams: () => new URLSearchParams(),
}));
// Keeps @sentry/nextjs out of jsdom (see DeleteMealButton.test.tsx).
vi.mock("../settings/actions", () => ({ setSetting: vi.fn() }));
vi.mock("./portions", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./portions")>()),
  fetchPortions: vi.fn(async () => [{ g: 0.4, desc: "1 capsule" }]),
}));

import { EntryActions } from "./DiaryActions";

describe("EntryActions", () => {
  beforeEach(() => {
    updateServingMock.mockReset().mockResolvedValue({ ok: true });
  });

  it("saves a portion under a gram as it is, not as 1 g", async () => {
    render(
      <EntryActions entryId="e1" foodId={7} currentGrams={0.4} currentQty={1} currentUnit="1 capsule" open />,
    );
    expect(await screen.findByText(/= 0\.4 g/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(updateServingMock).toHaveBeenCalled());
    expect(updateServingMock.mock.calls[0][0].gram_weight).toBeCloseTo(0.4);
  });

  it("keeps a weight in grams under a gram too", async () => {
    render(<EntryActions entryId="e1" currentGrams={0.25} currentQty={0.25} currentUnit="g" open />);
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(updateServingMock).toHaveBeenCalled());
    expect(updateServingMock.mock.calls[0][0].gram_weight).toBe(0.25);
  });

  it("starts a gram entry with its weight, including old rows stored as one serving", () => {
    render(<EntryActions entryId="e1" currentGrams={235} currentQty={1} currentUnit={null} open />);
    expect(screen.getByRole("spinbutton")).toHaveValue("235");
  });

  it("keeps an unlisted custom serving and scales its stored weight", async () => {
    render(<EntryActions entryId="e1" foodId={-12} currentGrams={90} currentQty={2} currentUnit="slice" open />);
    expect(screen.getByRole("button", { name: /slice/ })).toBeInTheDocument();
    fireEvent.change(screen.getByRole("spinbutton"), { target: { value: "1.5" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(updateServingMock).toHaveBeenCalledWith({
      id: "e1", serving_qty: 1.5, serving_unit: "slice", gram_weight: 67.5,
    }));
  });

  it("does not save a blank or zero quantity as one gram", () => {
    render(<EntryActions entryId="e1" currentGrams={2} currentQty={2} currentUnit="g" open />);
    for (const value of ["", "0", "-1"]) {
      fireEvent.change(screen.getByRole("spinbutton"), { target: { value } });
      expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
    }
    expect(updateServingMock).not.toHaveBeenCalled();
  });
});
