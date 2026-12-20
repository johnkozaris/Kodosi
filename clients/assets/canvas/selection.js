// Tells the app which words of a canvas page are selected and where they are, so that the app can put its
// key above them. Each app runs this in a script world of its own, where it first defines `tellSelection`.
// The page's own scripts see neither.
(() => {
  let held = false, asked = false;
  const tell = () => {
    asked = false;
    const selection = getSelection();
    const words = !held && selection && !selection.isCollapsed ? selection.toString().trim().slice(0, 2000) : "";
    let rect = null;
    if (words && selection.rangeCount) {
      const box = selection.getRangeAt(0).getBoundingClientRect();
      rect = { x: box.left, y: box.top, width: box.width, height: box.height };
    }
    tellSelection({ words, rect });
  };
  const soon = () => { if (!asked) { asked = true; requestAnimationFrame(tell); } };
  document.addEventListener("selectionchange", soon);
  addEventListener("mousedown", () => { held = true; soon(); }, true);
  addEventListener("mouseup", () => { held = false; soon(); }, true);
  addEventListener("scroll", soon, { capture: true, passive: true });
  addEventListener("resize", soon);
})();
