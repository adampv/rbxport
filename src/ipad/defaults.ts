// First-run settings for a finger. Upstream reads a stored object that lacks protectLibrary as an
// old user's writable library, so leaving it out would switch Library Protection off.
import type { PlayerLayout } from "../lib/layout";

const KEY = "rbl.preferences";
const SESSION = "rbl.session";
// Upstream's one-line player: play, pause, position and time, and the most room for the track list.
const LAYOUT: PlayerLayout = "simple";

export function seedDefaults(): void {
  // Only on the first start. After that upstream remembers what the person picks.
  if (localStorage.getItem(SESSION) === null) localStorage.setItem(SESSION, JSON.stringify({ layout: LAYOUT }));
  if (localStorage.getItem(KEY) !== null) return;
  localStorage.setItem(KEY, JSON.stringify({
    view: { browseFontSize: 2, browseLineSpace: 4, treeLineSpace: 4 },
    advanced: { protectLibrary: true, doubleClickToEdit: true },
    usbExport: { hideItunes: true },
  }));
}
