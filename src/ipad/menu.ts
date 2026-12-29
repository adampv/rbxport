// The Mac menu bar, drawn in the page. It sends the ids upstream's own menu sends.
import type { Backend } from "../ipc/types";
import { chooseDrive } from "./drives";

/** What only the iPad has. Every other entry sends its id to upstream's page. */
const OWN: Readonly<Record<string, () => void>> = { "ipad-drive": () => void chooseDrive(), "ipad-test": () => void test() };

/** Loaded only when it is wanted. */
export const test = async () => (await import("./trial")).openTest();

const MENUS: Record<string, readonly (readonly [string, string])[]> = {
  File: [["ipad-drive", "Choose USB Stick…"], ["import", "Import Track"], ["import-folder", "Import Folder"], ["import-xml", "Import rekordbox xml"],
    ["missing", "Display All Missing Files"], ["duplicates", "Display All Duplicated Files"], ["export-xml", "Export Collection in xml format"]],
  Edit: [["undo", "Undo"], ["redo", "Redo"]],
  View: [["info", "Information Window"], ["sub", "Sub-Browser Window"], ["layout-one", "1 Player"], ["layout-two", "2 Players"],
    ["layout-simple", "Simple Player"], ["layout-browser", "Full Browser"], ["locate-loaded", "Locate track loaded on deck"], ["settings", "Preferences"], ["ipad-test", "Test This iPad…"]],
};

let listener: ((id: string) => void) | null = null;
let labels: Readonly<Record<string, string>> = {};
const enabled = new Map<string, boolean>();

export function menuBackend(upstream: Backend): Partial<Backend> {
  return {
    onMenu: (next) => { listener = next; const stop = upstream.onMenu(next); return () => { listener = null; stop(); }; },
    setMenuLabels: (next, released) => { labels = next; return upstream.setMenuLabels(next, released); },
    setMenuEnabled: (items) => { for (const [id, on] of Object.entries(items)) enabled.set(id, on); return upstream.setMenuEnabled(items); },
  };
}

let history: readonly [string | null, string | null] = [null, null];
/** Upstream names the edit that Undo and Redo would act on. */
export function keepHistory(undo: string | null, redo: string | null): Promise<void> {
  history = [undo, redo];
  return Promise.resolve();
}

function open(anchor: HTMLElement) {
  document.querySelector("[data-ipad-menu]")?.remove();
  const sheet = document.createElement("div");
  sheet.dataset.ipadMenu = "";
  for (const [title, items] of Object.entries(MENUS)) {
    const column = sheet.appendChild(document.createElement("section"));
    column.appendChild(document.createElement("h2")).textContent = labels[title] ?? title;
    for (const [id, name] of items) {
      const item = column.appendChild(document.createElement("button"));
      item.type = "button"; item.dataset.menuId = id; item.textContent = (id === "undo" ? history[0] : id === "redo" ? history[1] : null) ?? labels[name] ?? name;
      item.disabled = enabled.get(id) === false;
      item.onclick = () => { sheet.remove(); const own = OWN[id]; if (own) own(); else listener?.(id); };
    }
  }
  sheet.style.top = `${anchor.getBoundingClientRect().bottom + 4}px`;
  document.body.appendChild(sheet);
}

export function installMenuButton() {
  const button = document.createElement("button");
  button.type = "button"; button.id = "ipad-menu"; button.setAttribute("aria-label", "Menu"); button.textContent = "☰";
  button.onclick = () => { const shown = document.querySelector("[data-ipad-menu]"); if (shown) shown.remove(); else open(button); };
  document.body.appendChild(button);
}
