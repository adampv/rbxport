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

let last: Promise<unknown> = Promise.resolve();
/**
 * Upstream writes the file into a folder of the app. Apple's dialog then asks where to keep it. One file after the other,
 * because only the last one is known.
 */
function kept<T>(write: () => Promise<T | null>): Promise<T | null> {
  const next = last.then(async () => {
    takeWritten(); // one that was never finished
    const done = await write();
    const file = takeWritten();
    return done === null || file === null || (await handOver(file)) ? done : null;
  });
  last = next.catch(() => null);
  return next;
}

/** Typed against upstream's interface: a renamed command fails the type check. */
function overrides(upstream: Backend): Partial<Backend> {
  return {
    ...menuBackend(upstream),
    // There is one window. Upstream draws these in the page when the opener says no.
    openPreferences: drawnInPage,
    openSyncWindow: drawnInPage,
    // Reports go to upstream's author, who does not make this version.
    openReportWindow: async () => {
      await upstream.tell("This iPad version is not made by the rbxport project. Please tell the person you got it from, not the project.", "Report a problem");
      return true;
    },
    openLogWindow: drawnInPage,
    openMissingFiles: drawnInPage,
    exportLoopWav: (...loop) => kept(() => upstream.exportLoopWav(...loop)),
    exportPlaylistFile: (...playlist) => kept(() => upstream.exportPlaylistFile(...playlist)),
    exportXml: () => kept(() => upstream.exportXml()),
    saveLogText: (text) => kept(() => upstream.saveLogText(text)),
    // An iPad app does not close itself: this would leave an empty screen.
    closeWindow: () => Promise.resolve(),
    // Offers no library on a drive. iPadOS may give the drive another path, and then the app would not find its library.
    // It cannot start itself again either, which is how upstream changes to another one.
    databaseDrives: async () => (await upstream.databaseDrives()).filter(({ current }) => current),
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
