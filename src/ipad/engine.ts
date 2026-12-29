// The commands that only the iPad's engine has (src-tauri/src/mobile/).
import { tauriInvoke } from "../ipc/invoke";
import { errorMessage } from "../lib/errorMessage";

/** What went wrong, for a person. An error from the engine holds its reason already, and errorMessage would add it once more. */
export const reason = (error: unknown): string => (error instanceof Error ? error.message : errorMessage(error));

export type ChooseKind = "drive" | "folder" | "song" | "file";

/** What the person chose, and nothing when they cancelled. `faults` names the songs that a player would trip over. */
export interface Chosen { paths: string[]; faults: string[] }

/** Shows Apple's dialog. */
export async function choose(kind: ChooseKind, several = false, endings: readonly string[] = []): Promise<Chosen> {
  return (await tauriInvoke())<Chosen>("ipad_choose", { kind, several, endings: [...endings] });
}

/** Where to write a file that the person will keep. */
export async function newFile(name: string): Promise<string> {
  return (await tauriInvoke())<string>("ipad_new_file", { name });
}

/** Shows Apple's dialog for keeping that file. False when the person cancelled. */
export async function handOver(file: string): Promise<boolean> {
  return (await tauriInvoke())<boolean>("ipad_hand_over", { file });
}
