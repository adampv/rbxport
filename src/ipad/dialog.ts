// Stands in for Tauri's dialog module, which cannot pick a folder on an iPad.
// eslint-disable-next-line no-restricted-imports -- it replaces a Tauri module, so it calls plugins the way that module does
import { invoke } from "@tauri-apps/api/core";
import * as real from "@tauri-apps/plugin-dialog";
export * from "@tauri-apps/plugin-dialog";
export const open = ((options: Parameters<typeof real.open>[0]) =>
  (options as { directory?: boolean })?.directory
    ? invoke("plugin:ipad-files|pick_folder", { options })
    : real.open(options)) as typeof real.open;
