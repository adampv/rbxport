// The commands that only the iPad's engine has (src-tauri/src/mobile/).
import { tauriInvoke } from "../ipc/invoke";

export type ChooseKind = "drive" | "folder" | "song" | "file";

/** Shows Apple's dialog. The paths of what the person chose, or none when they cancelled. */
export async function choose(kind: ChooseKind, several = false, endings: readonly string[] = []): Promise<string[]> {
  return (await tauriInvoke())<string[]>("ipad_choose", { kind, several, endings: [...endings] });
}

/** Where to write a file that the person will keep. */
export async function newFile(name: string): Promise<string> {
  return (await tauriInvoke())<string>("ipad_new_file", { name });
}

/** Shows Apple's dialog for keeping that file. False when the person cancelled. */
export async function handOver(file: string): Promise<boolean> {
  return (await tauriInvoke())<boolean>("ipad_hand_over", { file });
}
