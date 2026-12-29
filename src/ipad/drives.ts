// The way to open a stick to the app. iPadOS shows an app no drive that the person has not picked once.
import { getBackend } from "../ipc/client";
import { errorMessage } from "../lib/errorMessage";
import { choose } from "./engine";

const COLUMN = '.SyncManager-module__column[aria-label="Device"]';

export async function chooseDrive(): Promise<void> {
  try {
    await choose("drive");
  } catch (error) {
    await (await getBackend()).tell(errorMessage(error), "USB stick");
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
