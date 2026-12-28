// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Assistants } from "./Assistants";

const { bridge, copy } = vi.hoisted(() => ({ bridge: vi.fn(), copy: vi.fn() }));
vi.mock("./diary", () => ({ local: bridge }));

const secret = "nutriterm_mcp_" + "7".repeat(64);
let keys: { id: string; name: string; write: boolean; created: string }[];

beforeEach(() => {
  keys = [];
  copy.mockReset().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: copy } });
  bridge.mockReset().mockImplementation(async (method: string, ...args: never[]) => {
    if (method === "assistantCreate") {
      keys = [...keys, { id: "k" + keys.length, name: args[0], write: args[1], created: "2031-04-20" }];
      return { keys, key: secret };
    }
    if (method === "assistantRevoke") keys = keys.filter(key => key.id !== args[0]);
    return { keys };
  });
});
afterEach(cleanup);

const button = (name: string) => screen.findByRole<HTMLButtonElement>("button", { name });
async function make(name: string, access?: string) {
  fireEvent.change(await screen.findByLabelText("Assistant name"), { target: { value: name } });
  if (access) fireEvent.change(screen.getByLabelText("Access"), { target: { value: access } });
  await waitFor(async () => expect((await button("Create key")).disabled).toBe(false));
  fireEvent.click(await button("Create key"));
}

it("only lets an assistant read unless told otherwise, and shows its key once", async () => {
  render(<Assistants />);
  expect(screen.getByText(/^A cloud assistant sends what it reads to its provider\./)).toBeTruthy();
  await make("Kitchen");
  expect(await screen.findByText(secret)).toBeTruthy();
  expect(bridge).toHaveBeenLastCalledWith("assistantCreate", "Kitchen", false);
  expect(screen.getByRole("status").textContent).toBe("Copy this key now. It won’t be shown again.");
  expect(screen.getByText(location.origin + "/mcp")).toBeTruthy();
  fireEvent.click(await button("Copy key"));
  await button("Copied");
  expect(copy).toHaveBeenCalledWith(secret);
  fireEvent.click(await button("Done"));
  expect(screen.queryByText(secret)).toBeNull();
  await make("Helper", "write");
  expect(bridge).toHaveBeenLastCalledWith("assistantCreate", "Helper", true);
  await button("Revoke Helper");
  expect(screen.getAllByRole("term").map(row => row.textContent)).toEqual(["Kitchen Read only", "Helper Read and log"]);
  // The next one starts from reading only again.
  fireEvent.click(await button("Done"));
  expect(screen.getByLabelText<HTMLSelectElement>("Access").value).toBe("read");
});

it("revokes the one named and says when that failed", async () => {
  keys = [
    { id: "a", name: "Kitchen", write: false, created: "2031-04-20" },
    { id: "b", name: "Helper", write: true, created: "2031-04-20" },
  ];
  render(<Assistants />);
  fireEvent.click(await button("Revoke Helper"));
  await waitFor(() => expect(screen.queryByText("Helper")).toBeNull());
  expect(bridge).toHaveBeenLastCalledWith("assistantRevoke", "b");
  bridge.mockRejectedValueOnce(Error("Couldn’t save that."));
  await waitFor(async () => expect((await button("Revoke Kitchen")).disabled).toBe(false));
  fireEvent.click(await button("Revoke Kitchen"));
  expect((await screen.findByRole("alert")).textContent).toBe("Couldn’t save that.");
  expect(screen.getByText("Kitchen")).toBeTruthy();
});

it("leaves the key to select when it can’t be copied", async () => {
  copy.mockRejectedValue(Error("blocked"));
  render(<Assistants />);
  await make("Kitchen");
  fireEvent.click(await button("Copy key"));
  expect((await screen.findByRole("alert")).textContent).toBe("Select the key and copy it.");
  expect(screen.getByText(secret)).toBeTruthy();
});
