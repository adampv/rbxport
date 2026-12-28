// The iPad's version of upstream's backend client. Anything not named here is upstream's own.
import * as upstreamClient from "../ipc/client";
import type { Backend } from "../ipc/types";
import { awayBackend } from "./away";
import { keepHistory, menuBackend } from "./menu";

export * from "../ipc/client";

// Each replacement takes its type from the function it replaces, so an upstream rename or a changed
// signature stops the type check instead of quietly switching the replacement off.
/** iPadOS has no native track drag, so rows use the page's own drag and drop. */
export const nativeTrackDragging: typeof upstreamClient.nativeTrackDragging = () => false;
export const setHistoryMenu: typeof upstreamClient.setHistoryMenu = keepHistory;

const drawnInPage = () => Promise.resolve(false);

/** Typed against upstream's interface: a renamed command fails the type check. */
function overrides(upstream: Backend): Partial<Backend> {
  return {
    ...menuBackend(upstream),
    ...awayBackend(upstream),
    // There is one window. Upstream draws these in the page when the opener says no.
    openPreferences: drawnInPage,
    openSyncWindow: drawnInPage,
    openReportWindow: drawnInPage,
    openLogWindow: drawnInPage,
    openMissingFiles: drawnInPage,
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
