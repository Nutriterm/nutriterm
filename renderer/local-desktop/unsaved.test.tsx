// @vitest-environment jsdom
import { startTransition } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { QuickActivityAdd } from "../src/app/app/diary/DiaryActions";
import { ModalOverlay } from "../src/app/app/diary/ModalOverlay";
import { attempt, unanswered } from "../src/lib/unsaved";
import { local } from "./diary";

vi.mock("../src/app/app/diary/actions", () => ({}));
vi.mock("../src/app/app/diary/activity-catalog-actions", () => ({}));
vi.mock("../src/app/app/settings/actions", () => ({}));
vi.mock("../src/app/app/installed/mode", () => ({ localDiary: true }));
vi.mock("next/navigation", () => ({ useRouter: () => ({ refresh: vi.fn() }) }));

const saves = (...methods: string[]) => methods.map(method => JSON.stringify([method, ["2031-04-01", 250]]));
const page = saves("addWater", "addDailyMeal", "logWeight");
const dialog = saves("addDiaryEntry", "addQuickCalories", "createCustomFood", "addActivityFromCatalog", "kitchenSave");
const form = saves("addActivity");
function leaveUnanswered() {
  for (const save of [...page, ...form, ...dialog]) unanswered.set(save, "id of " + save);
}
afterEach(() => unanswered.clear());

it("forgets a dialog's unanswered saves when it closes, and no others", () => {
  leaveUnanswered();
  const { unmount } = render(<ModalOverlay label="Food search">Foods</ModalOverlay>);
  expect(unanswered.size).toBe(page.length + form.length + dialog.length);
  unmount();
  // A pour that may have been counted is still the same pour when retried.
  expect([...unanswered.keys()]).toEqual([...page, ...form]);
});

it("forgets an unanswered activity when its form closes", () => {
  render(<QuickActivityAdd date="2031-04-01" weightKg={70} />);
  fireEvent.click(screen.getByRole("button", { name: "+ Custom" }));
  leaveUnanswered();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect([...unanswered.keys()]).toEqual(page);
});

it("sends waiting saves when the page goes away, but none before one it needs", async () => {
  const sent: string[] = [];
  const replies: (() => void)[] = [];
  const invoke = (_command: string, { method, args }: { method: string; args: unknown[] }) => {
    sent.push(method + " " + args.at(-1));
    return new Promise<never>(done => { replies.push(() => done(null as never)); });
  };
  const settle = () => new Promise(done => setTimeout(done));
  window.__TAURI__ = { core: { invoke } as never };
  try {
    const day = "2031-04-01";
    for (const [method, value] of [["setSetting", 1], ["saveNote", "a"], ["addWater", 250], ["addWater", 500],
      ["addWater", -250], ["setSetting", 2], ["copyDayToToday", day], ["saveNote", "b"]] as const) {
      void local(method, day, value);
    }
    // One at a time, and in the desktop app always.
    window.dispatchEvent(new Event("pagehide"));
    await settle();
    expect(sent).toEqual(["setSetting 1"]);
    window.nutritermWeb = true;
    window.dispatchEvent(new Event("pagehide"));
    await settle();
    expect(sent.splice(0)).toEqual(["setSetting 1", "saveNote a", "addWater 250", "addWater 500"]);
    replies[0]();
    await settle();
    expect(sent.splice(0)).toEqual(["setSetting 2"]);
    for (const reply of replies.splice(1)) reply();
    await settle();
    expect(sent.splice(0)).toEqual(["addWater -250"]);
    replies[1]();
    await settle();
    expect(sent.splice(0)).toEqual(["copyDayToToday " + day]);
    replies[2]();
    await settle();
    expect(sent).toEqual(["saveNote b"]);
    replies[3]();
    await settle();
  } finally {
    delete window.__TAURI__;
    delete window.nutritermWeb;
  }
});

it("answers when a save throws, so leaving the page never waits for ever", async () => {
  const refresh = vi.fn();
  const answer = attempt(startTransition, async () => { throw Error("Broken"); }, refresh);
  const late = new Promise(resolve => setTimeout(resolve, 200, "no answer"));
  expect(await Promise.race([answer, late])).toBe(false);
  expect(refresh).not.toHaveBeenCalled();
});
