/** @vitest-environment jsdom */
import { beforeEach, expect, it, vi } from "vitest";
import type { Backend } from "../ipc/types";
import { awayBackend } from "./away";

const heard = vi.hoisted(() => new Map<string, (event: { payload: unknown }) => void>());
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(() => Promise.resolve()) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, handler: (event: { payload: unknown }) => void) => { heard.set(name, handler); return Promise.resolve(() => undefined); },
}));

const start = vi.fn(() => Promise.resolve());
const page = () => awayBackend({ startLinkExport: start, stopLinkExport: vi.fn(() => Promise.resolve()) } as unknown as Backend);
const says = () => document.querySelector("[role=status]")?.textContent;

beforeEach(() => { localStorage.clear(); start.mockClear(); document.body.replaceChildren(); });

it("says whether the person may leave, and nothing once all is done", () => {
  page();
  const tell = (payload: unknown) => { heard.get("ipad:may-leave")!({ payload }); };
  tell({ may: true, stick: false });
  expect(says()).toBe("You can use other apps.");
  tell({ may: true, stick: true });
  expect(says()).toContain("calls you back");
  tell({ may: false, stick: true });
  expect(says()).toContain("Stay in rbxport");
  expect(document.querySelectorAll("[role=status]")).toHaveLength(1);
  tell(null);
  expect(says()).toBeUndefined();
});

it("starts LINK again as it was, also from a page that was loaded anew", () => {
  void page().startLinkExport!("en0", undefined, "musical", "My songs");
  start.mockClear();
  page();
  heard.get("ipad:start-link")!({ payload: null });
  expect(start).toHaveBeenCalledWith("en0", null, "musical", "My songs");
});

it("leaves LINK off when the person has stopped it", () => {
  const backend = page();
  void backend.startLinkExport!("en0");
  void backend.stopLinkExport!();
  start.mockClear();
  heard.get("ipad:start-link")!({ payload: null });
  expect(start).not.toHaveBeenCalled();
});
