/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { AnalysisResult } from "../ipc/types";
import type { AnalysisPreferences } from "../lib/preferences";
import type { Analysis } from "../store/useAnalysis";
import { useAnalysis } from "./analysis";

const mocks = vi.hoisted(() => ({ analyseTrack: vi.fn(), invoke: vi.fn() }));
vi.mock("@/ipc/client", () => ({ getBackend: () => Promise.resolve({ analyseTrack: mocks.analyseTrack }) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

const preferences: AnalysisPreferences = {
  mode: "rbxport", concurrentTracks: 1, auto: true, firstBeatCue: false, bpmRange: "70-180", writeKeyTag: false, detectKey: true,
};
let host: HTMLDivElement;
let root: Root;
let analysis: Analysis;
const finish = new Map<string, () => void>();

function Harness({ held = false }: { held?: boolean }) {
  analysis = useAnalysis(undefined, undefined, preferences, held);
  return null;
}
const render = (held = false) => act(async () => { root.render(<Harness held={held} />); await Promise.resolve(); });
const add = (...ids: string[]) => act(async () => { analysis.add(ids.map((id) => ({ id, title: id }))); await Promise.resolve(); });
/** The lists the engine was given, as track names. */
const lists = () => mocks.invoke.mock.calls.map(([, list]) => (list as { tracks: { trackId: string }[] }).tracks.map((t) => t.trackId));

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  finish.clear();
  mocks.invoke.mockReset().mockResolvedValue(undefined);
  mocks.analyseTrack.mockReset().mockImplementation((id: string) => new Promise<AnalysisResult>((resolve) => {
    finish.set(id, () => { resolve({ trackId: id } as AnalysisResult); });
  }));
  host = document.createElement("div");
  root = createRoot(host);
  await render();
});
afterEach(() => { act(() => { root.unmount(); }); vi.unstubAllGlobals(); });

it("sends the waiting tracks with their settings once, not again after each track", async () => {
  await add("a", "b", "c");
  // `a` starts right after. The engine takes it off its list when the page asks for it.
  expect(lists().at(-1)).toEqual(["a", "b", "c"]);
  const sent = mocks.invoke.mock.calls.length;
  expect(mocks.invoke.mock.calls.at(-1)).toMatchObject(["ipad_analysis_waiting", { atOnce: 1, tracks: [{ mode: "rbxport", settings: { minBpm: 70, firstBeatCue: false } }, {}, {}] }]);
  await act(async () => { finish.get("a")!(); await Promise.resolve(); });
  await act(async () => { finish.get("b")!(); await Promise.resolve(); });
  expect(mocks.analyseTrack.mock.calls.map((call) => String(call[0]))).toEqual(["a", "b", "c"]);
  expect(mocks.invoke).toHaveBeenCalledTimes(sent);
  await add("d", "e");
  expect(lists().at(-1)).toEqual(["d", "e"]);
});

it("empties the engine's list when the person stops the run or a job holds it", async () => {
  await add("a", "b", "c");
  await render(true);
  expect(lists().at(-1)).toEqual([]);
  await render(false);
  expect(lists().at(-1)).toEqual(["b", "c"]);
  await act(async () => { analysis.cancel(); await Promise.resolve(); });
  expect(lists().at(-1)).toEqual([]);
});
