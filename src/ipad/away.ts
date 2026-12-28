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

/** Null when nothing runs. */
export type Leaving = { may: boolean; stick: boolean } | null;

/** Says whether the person may use other apps while something runs. */
export function tellPerson(leaving: Leaving): void {
  document.getElementById("ipad-away")?.remove();
  if (!leaving) return;
  const line = document.createElement("div");
  line.id = "ipad-away";
  line.setAttribute("role", "status");
  if (leaving.may) line.textContent = leaving.stick ? "You can use other apps. Leave the stick plugged in: rbxport calls you back for the last step." : "You can use other apps.";
  else line.textContent = leaving.stick ? "Stay in rbxport until the stick is finished." : "Stay in rbxport until this is finished.";
  document.body.appendChild(line);
}

// Not a variable: iPadOS can end the page's process while the person is away, and Tauri then loads the page again.
const LINK = "ipad.link";
type LinkSettings = Parameters<Backend["startLinkExport"]>;

export function awayBackend(upstream: Backend): Partial<Backend> {
  // A new page knows nothing of an older one's list, so tracks that were still waiting have to be added again.
  tellWaiting([], 1);
  void listen<Leaving>("ipad:may-leave", ({ payload }) => { tellPerson(payload); });
  // The engine ends LINK shortly before iPadOS pauses the app, and says so when the person is back.
  void listen("ipad:start-link", () => {
    const link = localStorage.getItem(LINK);
    if (link !== null) void upstream.startLinkExport(...(JSON.parse(link) as LinkSettings));
  });
  return {
    // Answers at once for a track the engine did while the page was asleep.
    analyseTrack: (trackId, mode = "rbxport", settings, keyTag, drawing, keyDisplay) =>
      invoke<AnalysisResult>("ipad_analyse_track", { trackId, mode, settings, keyTag, drawing, keyDisplay }),
    startLinkExport: (...args) => {
      localStorage.setItem(LINK, JSON.stringify(args));
      return upstream.startLinkExport(...args);
    },
    stopLinkExport: () => {
      localStorage.removeItem(LINK);
      return upstream.stopLinkExport();
    },
  };
}
