// One finger, three meanings: move at once = scroll; hold then move = drag; hold and let go = context menu.
// Drag is replayed as the HTML5 drag events upstream already listens for, so no upstream drop target changes.
const HOLD = 400, SLOP = 10;
const HANDS_OFF = "input, textarea, select, [data-testid=player-overview], [data-testid=player-detail], [role=menu], [role=slider], [role=separator]";
export function installTouchGestures(): void {
  let timer = 0, at = { x: 0, y: 0 }, from: Element | null = null, held = false, swallow = false, taken = false;
  let heading = false;
  const mouse = (type: string, target: EventTarget) => target.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, composed: true, clientX: at.x, clientY: at.y, button: 0, buttons: type === "mouseup" ? 0 : 1, view: window }));
  let source: HTMLElement | null = null, data: DataTransfer | null = null, over: Element | null = null;
  // Two fingers would make the whole page bigger than its window.
  window.addEventListener("gesturestart", (e) => e.preventDefault(), { passive: false });
  // Registered before src/main.tsx adds its own preventDefault, so this sees only what a component did.
  window.addEventListener("contextmenu", (e) => { if (!e.isTrusted) taken = e.defaultPrevented; });
  const fire = (type: string, target: Element) => target.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, composed: true, clientX: at.x, clientY: at.y, dataTransfer: data }));
  const reset = () => { heading = false; clearTimeout(timer); from = null; held = false; source = null; data = null; over = null; };
  // iPadOS can cancel a gesture, and a second finger can break into one. Upstream still has to hear
  // that it ended, or the column or track stays attached to the pointer.
  const abandon = () => {
    if (heading) mouse("mouseup", document.elementFromPoint(at.x, at.y) ?? window);
    else if (source) { if (over) fire("dragleave", over); fire("dragend", source); }
    reset();
  };
  window.addEventListener("touchstart", (e) => {
    abandon(); swallow = false;
    const t = e.touches[0];
    if (e.touches.length !== 1 || !t || !(e.target instanceof Element)) return;
    // A finger near a column edge takes the 4 px resize grip at once; there is nothing to scroll there.
    const head = e.target.closest("[role=columnheader]");
    const grip = head && [...document.querySelectorAll<HTMLElement>("[role=columnheader] > [role=separator]")].find((g) => Math.abs(g.getBoundingClientRect().right - t.clientX) < 12);
    if (grip) { at = { x: t.clientX, y: t.clientY }; from = grip; held = true; heading = true; swallow = true; mouse("mousedown", grip); return; }
    if (e.target.closest(HANDS_OFF)) return;
    at = { x: t.clientX, y: t.clientY }; from = e.target;
    timer = window.setTimeout(() => { held = true; }, HOLD);
  }, { capture: true, passive: true });
  window.addEventListener("touchmove", (e) => {
    const t = e.touches[0]; if (!from || !t) return;
    const far = Math.hypot(t.clientX - at.x, t.clientY - at.y) > SLOP;
    if (!held) { if (far) reset(); return; }
    if (e.cancelable) e.preventDefault();
    if (heading) { at = { x: t.clientX, y: t.clientY }; mouse("mousemove", document.elementFromPoint(at.x, at.y) ?? window); return; }
    if (!source) {
      if (!far) return;
      const head = from.closest("[role=columnheader]");
      if (head) { heading = true; swallow = true; mouse("mousedown", head); at = { x: t.clientX, y: t.clientY }; mouse("mousemove", head); return; }
      const el = from.closest<HTMLElement>("[draggable=true]"); if (!el) return;
      data = new DataTransfer();
      if (!fire("dragstart", el)) { reset(); return; }
      source = el; swallow = true;
    }
    at = { x: t.clientX, y: t.clientY };
    const under = document.elementFromPoint(at.x, at.y);
    if (under !== over) { if (under) fire("dragenter", under); if (over) fire("dragleave", over); over = under; }
    if (under) taken = !fire("dragover", under);
  }, { capture: true, passive: false });
  window.addEventListener("touchend", () => {
    if (heading) mouse("mouseup", document.elementFromPoint(at.x, at.y) ?? window);
    else if (source) { if (over && taken) fire("drop", over); fire("dragend", source); }
    else if (held && from) {
      taken = false;
      from.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, composed: true, clientX: at.x, clientY: at.y, button: 2, buttons: 2, view: window }));
      swallow = taken;
    }
    reset();
  }, true);
  window.addEventListener("touchcancel", abandon, true);
  // The tap that ends a hold must not also press what is under the finger. A trackpad click is no such tap.
  window.addEventListener("pointerdown", (e) => { if (e.isTrusted && e.pointerType === "mouse") swallow = false; }, true);
  for (const t of ["mousedown", "mouseup", "click"]) window.addEventListener(t, (e) => {
    if (!swallow || !e.isTrusted) return; e.stopImmediatePropagation(); e.preventDefault(); if (t === "click") swallow = false;
  }, true);
}
