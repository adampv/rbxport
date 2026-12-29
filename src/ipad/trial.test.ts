// @vitest-environment jsdom
// "Test This iPad" with a made-up engine: what it asks for, and what it leaves in the report.
import { beforeEach, expect, it, vi } from "vitest";
import type { Backend, Device, ExportProgress } from "../ipc/types";

const engine = vi.hoisted((): { asked: string[]; broken: Record<string, string>; bad: Set<string>; silent: string; run: number; refused: string; sync: string } => ({ asked: [], broken: {}, bad: new Set(), silent: "", run: 1, refused: "", sync: "done" }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, { step, stick }: { step: string; stick: string | null }) => {
    await Promise.resolve();
    // The engine's errors are such objects.
    const fail = (message: string, detail = "") => { throw { kind: "notFound", message, detail } as unknown as Error; };
    if (command === "ipad_choose") return engine.refused ? fail("Not taken.", engine.refused) : { paths: [], faults: [] };
    engine.asked.push(stick ? `${step} ${stick}` : step);
    if (engine.silent === step) return new Promise(() => {});
    if (engine.broken[step]) return fail(engine.broken[step]);
    return { good: !engine.bad.has(step), lines: [`answer to ${step}`], run: engine.run };
  },
}));

const sticks = [{ name: "MY STICK", path: "/x/1" }, { name: "MY STICK", path: "/x/2" }] as Device[];
const mark = (part: string, more = {}) => localStorage.setItem("ipad-test-away", JSON.stringify({ part, doing: "Writing 300 small files…", since: Date.now() - 4000, run: 1, onStick: true, asleep: false, megabytes: 0, ...more }));

/** Opens the test as after a new start of the page. */
async function open() {
  vi.resetModules();
  document.body.replaceChildren();
  const { __setBackend } = await import("../ipc/client");
  __setBackend({ listDevices: () => Promise.resolve(sticks), exportProgress: () => Promise.resolve([{ state: engine.sync } as ExportProgress]), appVersion: () => Promise.resolve("1.2.3"), linkPeers: () => Promise.resolve([]), confirm: () => Promise.resolve(true), tell: () => Promise.resolve() } as Partial<Backend> as Backend);
  const { openTest } = await import("./trial");
  void openTest();
  await vi.waitFor(() => expect(report()).toContain("answer to facts"));
}
const report = () => document.querySelector<HTMLTextAreaElement>("[data-ipad-test] textarea")?.value ?? "";
const buttons = () => [...document.querySelectorAll<HTMLButtonElement>("[data-ipad-test] button")];
/** Waits like a person for a button that can be tapped. */
async function tap(label: string, which = 0) {
  const wanted = () => buttons().filter((button) => button.textContent === label && !button.disabled);
  await vi.waitFor(() => expect(wanted().length).toBeGreaterThan(which));
  wanted()[which]?.click();
  await new Promise((drawn) => { setTimeout(drawn, 5); });
}
const listShown = () => vi.waitFor(() => expect(buttons().some((button) => button.textContent?.endsWith("PRO DJ LINK"))).toBe(true));

beforeEach(() => { localStorage.clear(); Object.assign(engine, { broken: {}, silent: "", run: 1, refused: "", sync: "done" }); engine.asked.length = 0; engine.bad.clear(); });

it("writes on the stick that was tapped, tidies up, and names no stick in the report", async () => {
  await open();
  await tap("Write on a USB stick");
  await tap("Use “MY STICK”", 1);
  await listShown();
  expect(engine.asked).toEqual(["facts", "begin /x/2", "write", "small", "big", "database", "end"]);
  expect(report()).toContain("app: 1.2.3");
  expect(report()).toContain("Write on a USB stick\n- answer to begin\n- answer to write");
  expect(report()).toMatch(/- answer to end\n- finished$/);
  expect(report()).not.toMatch(/MY STICK|\/x\//);
  expect(buttons().map((button) => button.textContent)).toContain("✓ Write on a USB stick");
  expect(localStorage.getItem("ipad-test-away")).toBeNull();
});

it("tidies up after an error and after a stop, too, and calls neither finished", async () => {
  await open();
  engine.broken["small"] = "The stick is full.";
  await tap("Write on a USB stick");
  await tap("Use “MY STICK”");
  await listShown();
  expect(engine.asked.slice(-2)).toEqual(["small", "end"]);
  expect(report()).toContain("- Writing 300 small files… The stick is full.\n- answer to end\n- STOPPED by this error");

  engine.broken["end"] = "The stick is gone.";
  await tap("Pull the stick out");
  await tap("Use “MY STICK”");
  await tap("Stop This Part");
  await listShown();
  expect(engine.asked.slice(-4)).toEqual(["begin /x/1", "write", "big", "end"]);
  expect(report()).toContain("- Tidying up… The stick is gone.\n- the test's folder may still be on the stick, and the next test on the same stick deletes it\n- stopped");

  // Nothing was written, so there is nothing to tidy up.
  engine.asked.length = 0;
  await tap("Write on a USB stick");
  await tap("Stop This Part");
  await listShown();
  expect(engine.asked).toEqual([]);
  expect(report()).toContain("Write on a USB stick\n- stopped");
});

it("does not wait for ever for a step that hangs, and says which one it was", async () => {
  await open();
  engine.silent = "write";
  await tap("Write on a USB stick");
  await tap("Use “MY STICK”");
  await vi.waitFor(() => expect(report()).toContain("- answer to begin\n- Writing and renaming files… NO ANSWER"));
  await tap("Stop This Part");
  await listShown();
  expect(report()).toMatch(/- Writing and renaming files… NO ANSWER after \d+ s\n- answer to end\n- stopped/);
});

it("goes on by itself when iPadOS had ended the app", async () => {
  await open();
  await tap("Leave the app");
  await tap("Use “MY STICK”");
  await vi.waitFor(() => expect(localStorage.getItem("ipad-test-away")).toContain("Go to the Home Screen"));
  engine.bad.add("awake");
  engine.run = 2;
  engine.asked.length = 0;
  await open();
  // The new app has forgotten the folder. It finds it again on the same stick, and deletes it.
  await tap("Use “MY STICK”");
  await listShown();
  expect(engine.asked).toEqual(["facts", "awake", "begin /x/1", "end"]);
  expect(localStorage.getItem("ipad-test-away")).toBeNull();
  expect(report()).toContain("- answer to sleep\n- answer to awake\n- answer to begin\n- answer to end\n- finished");
});

it("goes on by itself when iPadOS had closed only the page, and believes the app, not a check that failed", async () => {
  await open();
  await tap("Leave the app");
  await tap("Use “MY STICK”");
  await vi.waitFor(() => expect(localStorage.getItem("ipad-test-away")).toContain("Go to the Home Screen"));
  engine.bad.add("awake");
  engine.asked.length = 0;
  await open();
  await listShown();
  expect(engine.asked).toEqual(["facts", "awake", "end"]);
  expect(report()).toContain("- the page: iPadOS had closed it, and it came back by itself\n- answer to awake");
});

it("says what was going on when the page was closed or the app ended, and tidies up", async () => {
  mark("write");
  await open();
  await listShown();
  expect(engine.asked).toEqual(["facts", "end"]);
  expect(report()).toContain("- iPadOS had closed the page while it said: Writing 300 small files…\n- answer to end\n- not finished");
  mark("pull", { run: 7 });
  engine.asked.length = 0;
  await open();
  await tap("Use “MY STICK”");
  await listShown();
  expect(engine.asked).toEqual(["facts", "begin /x/1", "end"]);
  expect(report()).toContain("- THE APP HAD ENDED while it said: Writing 300 small files…\n- answer to begin\n- answer to end\n- not finished");
});

it("does not ask again what was answered before the page was closed", async () => {
  await open();
  await tap("Songs from a cloud drive");
  await tap("Yes");
  await tap("No");
  await vi.waitFor(() => expect(localStorage.getItem("ipad-test-away")).toContain("the cloud drive itself"));
  await open();
  await tap("Skip");
  await listShown();
  expect(report()).toMatch(/all its songs\? YES\n- .*in the list\? NO\n- iPadOS had closed the page .*\n- .*drive itself\? not tried\n- finished/);
});

it("says how much memory the page had when iPadOS closed it", async () => {
  for (const [run, what] of [[1, "closed the page"], [7, "ended the whole app"]] as const) {
    mark("page", { megabytes: 1920, run, onStick: false });
    await open();
    await listShown();
    expect(report()).toContain(`- iPadOS ${what} at 1920 MB, and it was back after 4 s`);
    expect(localStorage.getItem("ipad-test-away")).toBeNull();
  }
});

it("says why a stick was not taken", async () => {
  await open();
  await tap("Write on a USB stick");
  await tap("Choose USB Stick…");
  engine.refused = "the system calls its format x";
  await tap("Choose USB Stick…");
  await tap("Stop This Part");
  await listShown();
  expect(report()).toContain("- choosing a stick: cancelled\n- choosing a stick: Not taken. the system calls its format x\n- stopped");
});

it("lets nobody pull out a stick or fill the memory while a sync runs", async () => {
  await open();
  engine.sync = "copying";
  const waits = () => vi.waitFor(() => expect(document.querySelector("[data-ipad-test] h3 + p")?.textContent).toContain("still writing on a stick"));
  await tap("Check a finished stick");
  await tap("It Is Finished");
  await waits();
  await tap("It Has Finished");
  await waits();
  engine.sync = "failed";
  await tap("It Has Finished");
  await tap("It Is In Again");
  await tap("Use “MY STICK”");
  await listShown();
  expect(engine.asked).toEqual(["facts", "check /x/1"]);
  engine.sync = "publishing";
  for (const part of ["Pull the stick out", "Leave the app", "Fill the memory"]) {
    await tap(part);
    await waits();
    await tap("Stop This Part");
    await listShown();
  }
  expect(engine.asked).toEqual(["facts", "check /x/1"]);
});

it("makes room for the app while it asks, and comes back", async () => {
  await open();
  await tap("PRO DJ LINK");
  const hidden = () => [document.querySelector<HTMLElement>("[data-ipad-test]")?.hidden, document.querySelector<HTMLElement>("#ipad-test-tab")?.hidden];
  await tap("Hide");
  expect(hidden()).toEqual([true, false]);
  document.querySelector<HTMLElement>("#ipad-test-tab")?.click();
  expect(hidden()).toEqual([false, true]);
  await tap("Stop This Part");
  await tap("Close");
  expect(hidden()).toEqual([true, true]);
});
