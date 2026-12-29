// The iPad's version of upstream's backend client. Anything not named here is upstream's own.
import * as upstreamClient from "../ipc/client";
import type { Backend } from "../ipc/types";
import { takeWritten } from "./dialog";
import { handOver } from "./engine";
import { keepHistory, menuBackend } from "./menu";

export * from "../ipc/client";

// Each replacement takes its type from the function it replaces, so an upstream rename or a changed
// signature stops the type check instead of quietly switching the replacement off.
/** iPadOS has no native track drag, so rows use the page's own drag and drop. */
export const nativeTrackDragging: typeof upstreamClient.nativeTrackDragging = () => false;
export const setHistoryMenu: typeof upstreamClient.setHistoryMenu = keepHistory;

const drawnInPage = () => Promise.resolve(false);

/** Upstream writes the file into a folder of the app. Apple's dialog then asks where to keep it. */
async function kept<T>(write: Promise<T | null>): Promise<T | null> {
  const done = await write;
  const file = takeWritten();
  return done === null || file === null || (await handOver(file)) ? done : null;
}

/** Typed against upstream's interface: a renamed command fails the type check. */
function overrides(upstream: Backend): Partial<Backend> {
  return {
    ...menuBackend(upstream),
    // There is one window. Upstream draws these in the page when the opener says no.
    openPreferences: drawnInPage,
    openSyncWindow: drawnInPage,
    openReportWindow: drawnInPage,
    openLogWindow: drawnInPage,
    openMissingFiles: drawnInPage,
    exportLoopWav: (...loop) => kept(upstream.exportLoopWav(...loop)),
    exportPlaylistFile: (...playlist) => kept(upstream.exportPlaylistFile(...playlist)),
    exportXml: () => kept(upstream.exportXml()),
    saveLogText: (text) => kept(upstream.saveLogText(text)),
    // An iPad app does not close itself: this would leave an empty screen.
    closeWindow: () => Promise.resolve(),
    // Upstream's check needs the desktop updater, which the iPad app does not load.
    checkForUpdate: async () => ({
      currentVersion: await upstream.appVersion(),
      version: null,
      date: null,
      changes: [],
      ready: null,
      storeInstall: false,
      nixInstall: false,
    }),
  };
}

let ipad: Promise<Backend> | null = null;
export const getBackend: typeof upstreamClient.getBackend = () => {
  ipad ??= upstreamClient.getBackend().then((upstream) => ({ ...upstream, ...overrides(upstream) }));
  return ipad;
};
