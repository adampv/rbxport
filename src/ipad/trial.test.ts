// @vitest-environment jsdom
// "Test This iPad" with a made-up engine: what it asks for, and what it leaves in the report.
import { beforeEach, expect, it, vi } from "vitest";
import type { Backend, Device } from "../ipc/types";

const engine = vi.hoisted((): { asked: string[]; broken: Record<string, string>; bad: Set<string>; run: number } => ({ asked: [], broken: {}, bad: new Set(), run: 1 }));
vi.mock("../ipc/invoke", () => ({
  tauriInvoke: () => Promise.resolve((command: string, { step, stick }: { step: string; stick: string | null }) => {
    if (command !== "ipad_trial") return Promise.resolve([]);
    engine.asked.push(stick ? `${step} ${stick}` : step);
    if (engine.broken[step]) return Promise.reject(new Error(engine.broken[step]));
    return Promise.resolve({ good: !engine.bad.has(step), lines: [`answer to ${step}`], run: engine.run });
  }),
}));

const sticks = [{ name: "MY STICK", path: "/x/1" }, { name: "MY STICK", path: "/x/2" }] as Device[];

/** Opens the test as after a new start of the page. */
async function open() {
  vi.resetModules();
  document.body.replaceChildren();
  const { __setBackend } = await import("../ipc/client");
  __setBackend({ listDevices: () => Promise.resolve(sticks), appVersion: () => Promise.resolve("1.2.3"), linkPeers: () => Promise.resolve([]) } as Partial<Backend> as Backend);
  const { openTest } = await import("./trial");
  void openTest();
  await vi.waitFor(() => expect(report()).toContain("answer to facts"));
}
const report = () => document.querySelector<HTMLTextAreaElement>("[data-ipad-test] textarea")?.value ?? "";
const buttons = () => [...document.querySelectorAll<HTMLButtonElement>("[data-ipad-test] button")];
async function tap(label: string, which = 0) {
  await vi.waitFor(() => expect(buttons().filter((button) => button.textContent === label).length).toBeGreaterThan(which));
  buttons().filter((button) => button.textContent === label)[which]?.click();
  // A person sees the next screen before the next tap.
  await new Promise((drawn) => { setTimeout(drawn, 5); });
}
const listShown = () => vi.waitFor(() => expect(buttons().some((button) => button.textContent?.endsWith("PRO DJ LINK"))).toBe(true));

beforeEach(() => { localStorage.clear(); engine.asked.length = 0; engine.broken = {}; engine.bad.clear(); engine.run = 1; });

it("writes on the stick that was tapped, tidies up, and names no stick in the report", async () => {
  await open();
  await tap("Write on a USB stick");
  await tap("Use “MY STICK”", 1);
  await listShown();
  expect(engine.asked).toEqual(["facts", "begin /x/2", "write", "small", "big", "database", "end"]);
  expect(report()).toContain("app: 1.2.3");
  expect(report()).toContain("Write on a USB stick\n- answer to begin\n- answer to write");
  expect(report()).not.toMatch(/MY STICK|\/x\//);
});

it("tidies up after an error and after a stop, too", async () => {
  await open();
  engine.broken["small"] = "The stick is full.";
  await tap("Write on a USB stick");
  await tap("Use “MY STICK”");
  await listShown();
  expect(engine.asked.slice(-2)).toEqual(["small", "end"]);
  expect(report()).toContain("- STOPPED: The stick is full.\n- answer to end");

  await tap("Pull the stick out");
  await tap("Use “MY STICK”");
  await tap("Stop This Part");
  await listShown();
  expect(engine.asked.slice(-3)).toEqual(["begin /x/1", "write", "end"]);

  engine.broken["end"] = "The stick is gone.";
  await tap("✓ Write on a USB stick");
  await tap("Stop This Part");
  await listShown();
  expect(report()).toContain("Write on a USB stick\n- stopped\n- the test's folder may still be on the stick: The stick is gone.");
});

it("goes on by itself when iPadOS had ended the app", async () => {
  await open();
  await tap("Leave the app");
  await tap("Use “MY STICK”");
  await vi.waitFor(() => expect(localStorage.getItem("ipad-test-away")).toContain("away"));
  engine.bad.add("awake");
  engine.run = 2;
  engine.asked.length = 0;
  await open();
  // The new app has forgotten the folder. It finds it again on the same stick, and deletes it.
  await tap("Use “MY STICK”");
  await listShown();
  expect(engine.asked).toEqual(["facts", "awake", "begin /x/1", "end"]);
  expect(localStorage.getItem("ipad-test-away")).toBeNull();
  expect(report()).toContain("- answer to sleep\n- answer to awake\n- answer to begin\n- answer to end");
});

it("goes on by itself when iPadOS had closed only the page", async () => {
  await open();
  await tap("Leave the app");
  await tap("Use “MY STICK”");
  await vi.waitFor(() => expect(localStorage.getItem("ipad-test-away")).toContain("away"));
  engine.asked.length = 0;
  await open();
  await listShown();
  expect(engine.asked).toEqual(["facts", "awake", "end"]);
  expect(report()).toContain("- the page: iPadOS had closed it, and it came back by itself\n- answer to awake");
});

it("says how much memory the page had when iPadOS closed it", async () => {
  for (const [run, what] of [[1, "closed the page"], [7, "ended the whole app"]] as const) {
    localStorage.setItem("ipad-test-away", JSON.stringify({ part: "page", megabytes: 1920, since: Date.now() - 4000, run }));
    await open();
    await listShown();
    expect(report()).toContain(`- iPadOS ${what} at 1920 MB, and it was back after 4 s`);
    expect(localStorage.getItem("ipad-test-away")).toBeNull();
  }
});
