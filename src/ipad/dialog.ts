// Stands in for Tauri's dialog module, whose file dialogs do not fit an iPad: it cannot pick a folder, a song it gives is
// a copy that iPadOS throws away, and a file cannot be written to a place that is chosen first.
import type * as tauri from "@tauri-apps/plugin-dialog";
import { getBackend } from "../ipc/client";
import { choose, newFile } from "./engine";

export * from "@tauri-apps/plugin-dialog";

/** Read at once and not needed again. Everything else that upstream asks for is a song, and songs have to stay. */
const READ_ONCE = new Set(["xml", "jpg", "jpeg", "png"]);

async function pick(options: tauri.OpenDialogOptions = {}): Promise<string | string[] | null> {
  const endings = (options.filters ?? []).flatMap((filter) => filter.extensions);
  const readOnce = endings.length > 0 && endings.every((ending) => READ_ONCE.has(ending.toLowerCase()));
  const { paths, faults } = await choose(options.directory ? "folder" : readOnce ? "file" : "song", options.multiple === true, endings);
  if (faults.length > 0) await (await getBackend()).tell(["A player would stop or skip in these songs, so copy them to the iPad once more:", ...faults].join("\n\n"), "Damaged songs");
  return options.multiple ? (paths.length > 0 ? paths : null) : paths[0] ?? null;
}
export const open = pick as typeof tauri.open;

let written: string | null = null;
/** Upstream writes its file to this place. `client.ts` then lets the person choose where to keep it. */
export const save: typeof tauri.save = async (options) => {
  written = await newFile(options?.defaultPath ?? "");
  return written;
};
/** The file of the last `save`, once. */
export function takeWritten(): string | null {
  const file = written;
  written = null;
  return file;
}
