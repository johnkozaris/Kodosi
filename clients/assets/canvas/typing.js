// Tells the app whether the person writes in a page of the canvas, so that nothing opens over it by itself. Each app
// runs this in a script world of its own, where it first defines `tellTyping`.
(() => {
  let told = false;
  const tell = () => {
    const types = document.hasFocus() && document.activeElement?.matches(":read-write") === true;
    if (types !== told) tellTyping((told = types));
  };
  // The next element has the focus once this one lost it.
  for (const sign of ["focusin", "focusout", "focus", "blur"]) addEventListener(sign, () => setTimeout(tell), true);
})();
