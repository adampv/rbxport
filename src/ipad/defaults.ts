// First-run settings for a finger. Upstream starts with its library locked, because on a computer that library is
// rekordbox's own. Here it is an empty one of this app, and the first thing a person does is to import songs.
const KEY = "rbl.preferences";

export function seedDefaults(): void {
  if (localStorage.getItem(KEY) !== null) return;
  localStorage.setItem(KEY, JSON.stringify({
    view: { browseFontSize: 2, browseLineSpace: 4, treeLineSpace: 4 },
    advanced: { protectLibrary: false, doubleClickToEdit: true },
    // As rekordbox does it. A song that was never analyzed is on the stick without a waveform and a beat grid.
    analysis: { auto: true },
    usbExport: { hideItunes: true },
  }));
}
