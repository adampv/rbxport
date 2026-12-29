// The way to open a stick to the app. iPadOS shows an app no drive that the person has not picked once.
import { getBackend } from "../ipc/client";
import { errorMessage } from "../lib/errorMessage";
import { choose } from "./engine";

/** The last one is for sticks. Its label is a word, and upstream translates words. */
const COLUMN = ".SyncManager-module__column:last-child";

/** Null when the app has the stick, and otherwise the reason why not. */
export async function chooseDrive(): Promise<string | null> {
  const backend = await getBackend();
  // Stays until a stick that an iPad wrote has played on a real player (docs/ipad/stick-safety.md).
  const test = "This is a test version. Nobody has played a stick from it on a real player yet, so choose a stick that you do not need.";
  if (!(await backend.confirm(test, { yes: "Choose a Stick", no: "Cancel", title: "Test version" }))) return "cancelled";
  try {
    return (await choose("drive")).paths.length > 0 ? null : "cancelled";
  } catch (error) {
    const why = errorMessage(error);
    await backend.tell(why, "USB stick");
    return why;
  }
}

/** Upstream lists every drive by itself, so its Sync Manager has no such button. This one goes below its list. */
function addButton(): void {
  const column = document.querySelector(COLUMN);
  if (!column || column.querySelector("[data-ipad-drives]")) return;
  const box = document.createElement("div");
  box.dataset.ipadDrives = "";
  const button = box.appendChild(document.createElement("button"));
  button.type = "button";
  button.textContent = "Choose USB Stick…";
  button.onclick = () => void chooseDrive();
  box.appendChild(document.createElement("p")).textContent =
    "Plug the stick in and tap this button. Then tap the stick's name on the left, and Open. You do this once for each stick.";
  column.appendChild(box);
}

export function installDriveButton(): void {
  new MutationObserver(addButton).observe(document.documentElement, { childList: true, subtree: true });
}
