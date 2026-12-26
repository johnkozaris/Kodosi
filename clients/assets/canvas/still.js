// Moves a page of the canvas for a person who draws on pictures of it, view by view, and gives it back as it was.
// Each app runs this in a script world of its own and calls `kodosiPage` there. The page's own scripts see nothing.
var kodosiPage = (() => {
  const page = document.scrollingElement ?? document.documentElement;
  let seen;
  let bar;
  let laid;

  const all = () => [...document.body.querySelectorAll("*")];
  const box = (element) => {
    const { left, top, width, height } = element.getBoundingClientRect();
    return [left, top, width, height];
  };
  const go = (line) => {
    page.scrollTo({ top: line, behavior: "instant" });
    return page.scrollTop;
  };
  const restyle = (element, style) => {
    if (style === null) element.removeAttribute("style");
    else element.setAttribute("style", style);
  };
  // What hangs over the page would be in every picture of it again. Says whether this element can do that.
  const lay = (element) => {
    const { position } = getComputedStyle(element);
    if (position === "fixed") element.style.setProperty("visibility", "hidden", "important");
    if (position === "sticky") {
      element.style.setProperty("position", "relative", "important");
      element.style.setProperty("inset", "auto", "important");
    }
    return position === "fixed" || position === "sticky";
  };
  // A bar that hangs has another place once it lies on the page, or none.
  const hangs = (element) => {
    const [style, before] = [element.getAttribute("style"), box(element)];
    if (!lay(element)) return false;
    const { visibility } = getComputedStyle(element);
    const after = box(element);
    restyle(element, style);
    return before[2] * before[3] > 0 && (visibility === "hidden" || Math.abs(after[1] - before[1]) > 1);
  };

  return {
    // The line at the top of the view, the size of the view, the height of the page, and the boxes that hang over the
    // view: left, top, width, height. `scale` is how large the app shows a pixel of the page: a phone can show a wide
    // page small. From now on the scroll bar keeps its room and shows nothing, and no caret blinks.
    place() {
      document.activeElement?.blur();
      seen = { top: page.scrollTop, width: innerWidth, height: innerHeight };
      bar ??= page.style.scrollbarColor;
      page.style.scrollbarColor = "transparent transparent";
      const { scale, width, height } = visualViewport;
      // A page that the person zoomed in on stays as it is, with nothing above or below.
      if (scale > 1.01) return { top: 0, width, height, scale, whole: height, over: [] };
      const whole = page.scrollHeight - innerHeight < 2 ? innerHeight : page.scrollHeight;
      return { ...seen, scale, whole, over: all().filter(hangs).map(box) };
    },
    // Brings a line to the top, or as near as the page goes, with nothing that hangs over it. Says which one is there.
    // In a view of another size the lines lie elsewhere, so there it says nothing.
    show(line) {
      if (innerWidth !== seen.width || innerHeight !== seen.height) return null;
      laid ??= all().map((element) => [element, element.getAttribute("style")]).filter(([element]) => lay(element));
      return go(line);
    },
    // Gives the page back at this line, or where it was.
    rest(line = seen.top) {
      for (const [element, style] of laid ?? []) restyle(element, style);
      page.style.scrollbarColor = bar ?? "";
      bar = laid = undefined;
      go(line);
    },
  };
})();
