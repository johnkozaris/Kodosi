import { say } from "@notes/words";
import { type GlyphName, glyph, type IconName, icon } from "./signs";

export function trackPointer(
  element: Element,
  down: PointerEvent,
  move: (event: PointerEvent) => void,
  clear: () => void,
  finish: (up: PointerEvent | undefined) => void,
): () => void {
  const id = down.pointerId;
  const listener = new AbortController();
  const options = { signal: listener.signal };
  const stop = () => {
    if (listener.signal.aborted) return;
    listener.abort();
    try {
      if (element.hasPointerCapture(id)) element.releasePointerCapture(id);
    } catch {
      // The page may already be detached.
    }
    clear();
  };
  const end = (event?: PointerEvent) => {
    if (event && event.pointerId !== id) return;
    stop();
    finish(event?.type === "pointerup" ? event : undefined);
  };
  try {
    element.setPointerCapture(id);
  } catch {
    // The window still receives events if capture is unavailable.
  }
  window.addEventListener(
    "pointermove",
    (event) => {
      if (event.pointerId === id) move(event);
    },
    options,
  );
  window.addEventListener("pointerup", end, options);
  window.addEventListener("pointercancel", end, options);
  window.addEventListener("lostpointercapture", end, options);
  window.addEventListener("pagehide", () => end(), options);
  window.addEventListener("blur", () => end(), options);
  document.addEventListener(
    "visibilitychange",
    () => {
      if (document.hidden) end();
    },
    options,
  );
  return stop;
}

/** Whether something may move by itself. It may not where a person wants it calm, nor on e-paper. */
export function mayMove(): boolean {
  const { motion, paper } = document.documentElement.dataset;
  const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
  return !calm && motion !== "reduce" && paper !== "on";
}

/** Draws at most once for each picture that the screen shows. */
export function painter(draw: () => void): { ask(): void; stop(): void } {
  let frame: number | undefined;
  return {
    ask() {
      frame ??= requestAnimationFrame(() => {
        frame = undefined;
        draw();
      });
    },
    stop() {
      if (frame !== undefined) cancelAnimationFrame(frame);
      frame = undefined;
    },
  };
}

export function make<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  element.className = className;
  if (text !== undefined) element.textContent = text;
  return element;
}

export function button(className: string, text?: string): HTMLButtonElement {
  const element = make("button", className, text);
  element.type = "button";
  return element;
}

export function iconButton(className: string, name: IconName, text: string): HTMLButtonElement {
  const element = button(className);
  element.append(icon(name));
  label(element, text);
  return element;
}

/** A key of the tools over the page. */
export function toolButton(className: string, name: GlyphName, text: string): HTMLButtonElement {
  const element = button(className);
  element.append(glyph(name));
  label(element, text);
  return element;
}

/** Leaves the caret and what is selected where they are when somebody presses something here, unless one writes in it. */
export function keepCaret(root: HTMLElement): void {
  root.addEventListener("mousedown", (event) => {
    const { target } = event;
    if (target instanceof Element && !target.closest("input, textarea, [contenteditable]"))
      event.preventDefault();
  });
}

/** A menu that draws itself each time it opens. */
export function popover(
  id: string,
  name: string,
  draw: () => void,
  className: string,
): HTMLElement {
  const root = make("div", `popover ${className}`);
  root.id = id;
  root.popover = "auto";
  root.setAttribute("role", "dialog");
  root.setAttribute("aria-label", name);
  root.addEventListener("beforetoggle", (event) => {
    if (event.newState === "open") draw();
  });
  return root;
}

export function isOpen(menu: HTMLElement): boolean {
  return menu.matches(":popover-open");
}

/** One thing to do in a menu, which closes before it. */
export function menuKey(
  name: IconName,
  text: string,
  run: () => void,
  className = "",
): HTMLButtonElement {
  const key = button(`share-action ${className}`.trim());
  key.append(icon(name), make("span", "", text));
  key.addEventListener("click", () => {
    key.closest<HTMLElement>("[popover]")?.hidePopover();
    run();
  });
  return key;
}

/** One of several things in a menu to pick from, with a line that says more about it. */
export function pickRow(
  sign: Element,
  name: string,
  about: string,
  run: () => void,
): HTMLButtonElement {
  const row = button("pick-row");
  const words = make("span", "pick-words");
  words.append(make("span", "pick-name clip", name));
  if (about) words.append(make("span", "pick-about clip", about));
  row.append(sign, words);
  row.addEventListener("click", run);
  return row;
}

/** Takes the files that somebody drops on an element, and says while there are some over it. */
export function dropZone(
  element: HTMLElement,
  over: (on: boolean) => void,
  take: (files: File[]) => boolean,
): void {
  let depth = 0;
  const turn = (to: number) => {
    depth = Math.max(0, to);
    over(depth > 0);
  };
  const carries = (event: DragEvent) => {
    if (!event.dataTransfer?.types.includes("Files")) return false;
    event.preventDefault();
    return true;
  };
  element.addEventListener("dragenter", (event) => {
    if (carries(event)) turn(depth + 1);
  });
  element.addEventListener("dragover", carries);
  element.addEventListener("dragleave", () => turn(depth - 1));
  element.addEventListener("drop", (event) => {
    turn(0);
    if (!take([...(event.dataTransfer?.files ?? [])])) return;
    event.preventDefault();
    event.stopPropagation();
  });
}

/** Ends what a person types in an element. A word that is being composed is there before this is over. */
export function leave(root: Node): void {
  const active = document.activeElement;
  if (active instanceof HTMLElement && root.contains(active)) active.blur();
}

export function pickerHeading(menu: HTMLElement): HTMLElement {
  const row = make("div", "picker-heading");
  const close = toolButton("tool", "close", say("Close"));
  close.popoverTargetElement = menu;
  close.popoverTargetAction = "hide";
  row.append(make("h3", "", menu.getAttribute("aria-label")!), close);
  return row;
}

export function arrange(parent: Element, children: readonly Node[]): void {
  const kept = new Set<Node>(children);
  let at = parent.firstChild;
  const drop = () => {
    const gone = at;
    at = at?.nextSibling ?? null;
    gone?.remove();
  };
  for (const child of children) {
    while (at && !kept.has(at)) drop();
    if (child === at) at = at.nextSibling;
    else parent.insertBefore(child, at);
  }
  while (at) drop();
}

// The first and last candidate keys can fall just outside the composition events.
export function composingKey(event: KeyboardEvent): boolean {
  return event.isComposing || event.keyCode === 229;
}

export function moveFocus(
  event: KeyboardEvent,
  root: HTMLElement,
  selector: string,
  from = document.activeElement,
): void {
  if (event.metaKey || event.ctrlKey || event.altKey || composingKey(event)) return;
  if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
  const items = [...root.querySelectorAll<HTMLElement>(selector)];
  const at = items.findIndex((item) => item === from);
  if (at < 0) return;
  event.preventDefault();
  event.stopPropagation();
  switch (event.key) {
    case "Home":
      items[0]?.focus();
      break;
    case "End":
      items.at(-1)?.focus();
      break;
    case "ArrowUp":
      items.at(at - 1)?.focus();
      break;
    default:
      items[(at + 1) % items.length]?.focus();
  }
}

export function label(element: HTMLElement, text: string): void {
  hint(element, text);
  if (element.getAttribute("aria-label") !== text) element.setAttribute("aria-label", text);
}

/**
 * Words that show beside an element while the pointer rests on it. The view draws them itself, in its own
 * look: a browser's own hint is a white box on a dark page.
 */
export function hint(element: HTMLElement, text: string | undefined): void {
  if (!text) delete element.dataset.hint;
  else if (element.dataset.hint !== text) element.dataset.hint = text;
  watchHints();
}

const hints: {
  box: HTMLElement | undefined;
  over: HTMLElement | undefined;
  timer: ReturnType<typeof setTimeout> | undefined;
} = { box: undefined, over: undefined, timer: undefined };

function watchHints(): void {
  if (hints.box) return;
  const box = make("div", "hint");
  box.popover = "manual";
  box.setAttribute("role", "tooltip");
  document.body.append(box);
  hints.box = box;
  const hide = () => {
    clearTimeout(hints.timer);
    hints.over = undefined;
    if (isOpen(box)) box.hidePopover();
  };
  const show = (target: HTMLElement) => {
    const text = target.dataset.hint;
    // A key that shows its words needs no hint.
    if (!text || !target.isConnected || target.innerText.trim() === text) return;
    box.textContent = text;
    // Shown last, it lies above any open menu in the top layer.
    box.showPopover();
    const at = target.getBoundingClientRect();
    const size = box.getBoundingClientRect();
    const left = Math.max(
      6,
      Math.min(innerWidth - size.width - 6, at.left + at.width / 2 - size.width / 2),
    );
    const below = at.bottom + 6;
    box.style.left = `${left}px`;
    box.style.top = `${below + size.height > innerHeight - 6 ? at.top - size.height - 6 : below}px`;
  };
  document.addEventListener("pointerover", (event) => {
    const target =
      event.pointerType === "mouse" && event.target instanceof Element
        ? (event.target.closest<HTMLElement>("[data-hint]") ?? undefined)
        : undefined;
    if (target === hints.over) return;
    hide();
    if (!target) return;
    hints.over = target;
    hints.timer = setTimeout(() => show(target), 600);
  });
  for (const type of ["pointerdown", "keydown", "wheel"])
    document.addEventListener(type, hide, true);
  addEventListener("blur", hide);
}
