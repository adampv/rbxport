// What the page asks the engine to do differently on the iPad, because iPadOS puts the page to sleep within
// seconds of the person leaving the app. The engine's half is `src-tauri/src/mobile/jobs.rs`.
// eslint-disable-next-line no-restricted-imports -- commands that only the iPad app has, so not in src/ipc
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { AnalysisResult, AnalysisSettings, Backend, KeyDisplay } from "../ipc/types";

export interface WaitingTrack {
  trackId: string;
  mode: "rekordbox" | "rbxport";
  settings: AnalysisSettings | undefined;
  keyTag: KeyDisplay | undefined;
  keyDisplay: KeyDisplay | undefined;
}

/** The tracks that have not started. An empty list stops the engine from starting any by itself. */
export function tellWaiting(tracks: WaitingTrack[], atOnce: number): void {
  void invoke("ipad_analysis_waiting", { tracks, atOnce });
}

export function awayBackend(upstream: Backend): Partial<Backend> {
  let link: Parameters<Backend["startLinkExport"]> | null = null;
  // A new page knows nothing of an older one's list.
  tellWaiting([], 1);
  // The engine ends LINK shortly before iPadOS pauses the app, and says so when the person is back.
  void listen("ipad:start-link", () => { if (link) void upstream.startLinkExport(...link); });
  return {
    // Answers at once for a track the engine did while the page was asleep.
    analyseTrack: (trackId, mode = "rbxport", settings, keyTag, drawing, keyDisplay) =>
      invoke<AnalysisResult>("ipad_analyse_track", { trackId, mode, settings, keyTag, drawing, keyDisplay }),
    startLinkExport: (...args) => {
      link = args;
      return upstream.startLinkExport(...args);
    },
    stopLinkExport: () => {
      link = null;
      return upstream.stopLinkExport();
    },
  };
}
