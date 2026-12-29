// Touch rules for the track list and menus. Everything here is capture-phase on window, ahead of React.
let touch = false, lastTap = { t: 0, row: null as Element | null };
export function installTapRules(): void {
  window.addEventListener("pointerdown", (e) => { if (e.isTrusted) touch = e.pointerType !== "mouse"; }, true);
  // A trackpad really hovers. The mouse events a finger fakes come without a pointermove of their own.
  window.addEventListener("pointermove", (e) => { if (e.isTrusted && e.pointerType === "mouse") touch = false; }, true);
  // A finger has no hover: the mouseover it fakes would open a submenu that the click then closes.
  // React derives onMouseEnter from mouseout as well as mouseover, so both are held back.
  const inMenu = (n: EventTarget | null) => n instanceof Element && n.closest("[role=menu]") !== null;
  for (const t of ["mouseover", "mouseout"] as const) window.addEventListener(t, (e) => {
    if (touch && (inMenu(e.target) || inMenu(e.relatedTarget))) e.stopImmediatePropagation();
  }, true);
  window.addEventListener("dblclick", (e) => {
    if (!touch || !e.isTrusted || !(e.target instanceof Element)) return;
    if (e.target.closest("[role=row][aria-selected] [data-col]")) e.stopImmediatePropagation();
  }, true);
  window.addEventListener("click", (e) => {
    if (!touch || !e.isTrusted || !(e.target instanceof Element) || e.target.closest("button, input, select")) return;
    const row = e.target.closest("[role=row][aria-selected]");
    if (!row) return;
    // Two taps on one row load it, whatever the column and however slow; neither opens an editor.
    const again = row === lastTap.row && e.timeStamp - lastTap.t < 600;
    lastTap = again ? { t: 0, row: null } : { t: e.timeStamp, row };
    setTimeout(() => {
      document.dispatchEvent(new PointerEvent("pointerdown", { pointerType: "mouse" })); // cancels the pending rename
      if (again) row.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, cancelable: true, view: window }));
    }, 0);
  }, true);
}
