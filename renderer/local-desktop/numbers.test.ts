import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, it } from "vitest";
import { LIMITS, numberError, numberHint, readNumber } from "@/lib/numbers";

// The cases and limits that every Nutriterm program is tested against.
const shared = JSON.parse(readFileSync(resolve(__dirname, "../../tests/fixtures/numbers.json"), "utf8")) as {
  numbers: { text: string; value?: number; message?: string }[];
  limits: Record<string, [number, number]>;
};

it("reads numbers as the other programs do", () => {
  expect(shared.numbers.length).toBeGreaterThan(40);
  for (const { text, value, message } of shared.numbers) {
    expect(readNumber(text), text).toBe(value ?? NaN);
    expect(numberHint(text), text).toBe(message ?? "");
    const unread = text.trim() && value === undefined;
    expect(numberError(text), text).toBe(message ?? (unread ? "Enter a number." : ""));
  }
});

it("has the same limits", () => {
  expect(Object.keys(LIMITS).length).toBeGreaterThan(10);
  expect(shared.limits).toMatchObject(LIMITS);
});
