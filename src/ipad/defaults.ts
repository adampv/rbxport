// First-run settings for a finger. Upstream reads a stored object that lacks protectLibrary as an
// old user's writable library, so leaving it out would switch Library Protection off.
const KEY = "rbl.preferences";

export function seedDefaults(): void {
  if (localStorage.getItem(KEY) !== null) return;
  localStorage.setItem(KEY, JSON.stringify({
    view: { browseFontSize: 2, browseLineSpace: 4, treeLineSpace: 4 },
    advanced: { protectLibrary: true, doubleClickToEdit: true },
    usbExport: { hideItunes: true },
  }));
}
