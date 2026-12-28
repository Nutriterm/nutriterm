// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Connections } from "./Connections";
import { assistantGuide } from "./locations";

const { bridge } = vi.hoisted(() => ({ bridge: vi.fn() }));
vi.mock("./diary", () => ({ local: bridge }));

beforeEach(() => { bridge.mockReset().mockResolvedValue({ keys: [] }); });
afterEach(cleanup);

const rows = () => screen.getAllByRole("term").map(row => row.parentElement!.textContent);

it("says where the desktop's connections are set up", async () => {
  render(<Connections />);
  expect(rows()).toEqual(["Apple Health, Health ConnectIn the phone app", "AI assistantsSet up ↗"]);
  expect(screen.queryByLabelText("Assistant name")).toBeNull();
  expect(bridge).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Set up AI assistants" }));
  expect(bridge).toHaveBeenCalledWith("openAssistants");
  expect(screen.queryByRole("alert")).toBeNull();
});

it("gives the address if no browser opens", async () => {
  bridge.mockRejectedValueOnce(new Error("no browser"));
  render(<Connections />);
  fireEvent.click(screen.getByRole("button", { name: "Set up AI assistants" }));
  expect((await screen.findByRole("alert")).textContent).toContain(assistantGuide);
});

it("makes assistant keys on the web, beside the guide", async () => {
  render(<Connections web />);
  expect(await screen.findByLabelText("Assistant name")).toBeTruthy();
  expect(rows()).toEqual(["Apple Health, Health ConnectIn the phone app"]);
  expect(screen.getByRole("link").getAttribute("href")).toBe(assistantGuide);
  expect(bridge).toHaveBeenCalledWith("assistantKeys");
});
