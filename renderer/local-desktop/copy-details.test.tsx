// @vitest-environment jsdom
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { CopyDetails } from "./CopyDetails";

const host = {
  build: "Homebrew · macos-arm64", system: "macOS 15.6.1 · aarch64", sync: true,
  // None of this belongs in a report, whatever a host sends.
  server: "https://diary.zelda.example", dir: "/home/zelda/diary", pairing: "secret-key",
};

function open(web = false) {
  window.__TAURI__ = { core: { invoke: vi.fn().mockResolvedValue(host) } };
  return render(<div data-theme="paper">
    <h2>Zelda</h2><p>Marzipan 340 kcal</p>
    <CopyDetails version="1.0.0" web={web} />
  </div>);
}

function clipboard(writeText?: (text: string) => Promise<void>) {
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: writeText && { writeText } });
}

afterEach(() => { clipboard(); history.replaceState(null, "", "/"); });

it("copies exactly the version, build, system, screen, theme and sync state", async () => {
  const copied: string[] = [];
  clipboard(async text => { copied.push(text); });
  history.replaceState(null, "", "/app/diary?date=2026-03-04");
  localStorage.setItem("nutriterm.key", "secret-key");
  const { container } = open();
  fireEvent.click(screen.getByText("Copy details"));
  await screen.findByText("Copied");
  expect(screen.getByRole("status").textContent).toBe("Version details copied.");
  expect(copied).toEqual([[
    "Nutriterm 1.0.0 · desktop",
    "Build: Homebrew · macos-arm64",
    "System: macOS 15.6.1 · aarch64",
    `Browser: ${navigator.userAgent}`,
    `Screen: ${window.screen.width} × ${window.screen.height}, window ${innerWidth} × ${innerHeight}, scale 1`,
    "Theme: Field Notes",
    "Sync: set up",
  ].join("\n")]);
  // What was copied is also on the page.
  expect(container.querySelector("pre")!.textContent).toBe(copied[0]);
  for (const secret of ["zelda", "marzipan", "340", "2026-03-04", "secret", "https", "localhost", "/home"]) {
    expect(copied[0].toLowerCase()).not.toContain(secret);
  }
});

it("copies the text on the page where the browser offers no clipboard", async () => {
  let selected = "";
  document.execCommand = vi.fn(() => { selected = String(getSelection()); return true; });
  const { container } = open(true);
  fireEvent.click(screen.getByText("Copy details"));
  await screen.findByText("Copied");
  expect(selected).toBe(container.querySelector("pre")!.textContent);
  expect(selected).toContain("Nutriterm 1.0.0 · web\n");
  expect(selected).toContain("Server: macOS 15.6.1");
  vi.mocked(document.execCommand).mockReturnValue(false);
  fireEvent.click(screen.getByText("Copied"));
  await waitFor(() =>expect(screen.getByRole("status").textContent).toBe("Select and copy the text."));
});
