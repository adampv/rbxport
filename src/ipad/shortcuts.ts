// Command is the right modifier on an iPad keyboard, but there is no Mac menu bar to answer the
// menu's keys, so the page answers them the way it does on Windows.
import { menuAccelerator as upstream, type KeyChord, type Platform } from "../lib/shortcuts";

export * from "../lib/shortcuts";

export function menuAccelerator(chord: KeyChord, _platform: Platform, released: readonly string[] = []): string | null {
  // Named one by one: a KeyboardEvent's fields do not survive a spread.
  const shown = { key: chord.key, shiftKey: chord.shiftKey === true, altKey: chord.altKey === true };
  return upstream({ ...shown, ctrlKey: chord.metaKey === true, metaKey: false }, { mac: false }, released);
}
