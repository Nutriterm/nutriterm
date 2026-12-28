// @vitest-environment jsdom
import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ModalOverlay } from "./ModalOverlay";

afterEach(cleanup);

test("Escape closes a dialog that changes during the same key press", () => {
  const before = vi.fn(), after = vi.fn();
  let change = () => {};
  const other = () => change();
  // Heard first, as a save that finishes at that moment would be.
  document.addEventListener("keydown", other);
  const { rerender } = render(<ModalOverlay label="Setup" onClose={before}>Step 1</ModalOverlay>);
  change = () => rerender(<ModalOverlay label="Setup" onClose={after}>Step 2</ModalOverlay>);
  // fireEvent would hold the change back until every listener had run.
  document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  document.removeEventListener("keydown", other);
  expect(before.mock.calls.length + after.mock.calls.length).toBe(1);
});
