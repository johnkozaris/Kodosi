import { Caret } from "./caret";
import { type Box, carry } from "./carry";
import { Follower } from "./follower";
import { MOVES, still } from "./motion";

export interface Cursor {
  works(on: boolean): void;
  box(): Box | null;
  destroy(): void;
}

const TYPED = ".row-input, .handle-input, .code-input";
const IDLE_MS = 600;

/** The block that stands for the cursor. The page before can have left one here. */
function block(reduced: boolean): HTMLElement {
  const left = document.getElementById("cursor");
  if (left) return left;
  const root = document.documentElement;
  const arrived = Number.parseFloat(root.style.getPropertyValue("--arrived")) || 0;
  const node = document.createElement("div");
  node.id = "cursor";
  node.setAttribute("aria-hidden", "true");
  if (root.classList.contains("arrive") && !reduced)
    node.style.animationDelay = `${0.52 - arrived - performance.now() / 1000}s`;
  document.body.appendChild(node);
  return node;
}

/** The painter of the block. While it moves fast, it is drawn out. */
function painter({ style }: HTMLElement) {
  let width = 0;
  let height = 0;
  return ({ at, speed }: Follower, cell: Box) => {
    if (width !== cell.w || height !== cell.h) {
      width = cell.w;
      height = cell.h;
      style.width = `${width.toFixed(2)}px`;
      style.height = `${height.toFixed(2)}px`;
      style.borderRadius = `${Math.max(1, width * 0.1).toFixed(1)}px`;
    }
    const long = Math.min(Math.abs(speed.x) * 0.012, at.w * 2);
    const tall = Math.min(Math.abs(speed.y) * 0.012, at.h * 1.2);
    const x = speed.x > 0 ? at.x - long : at.x;
    const bottom = at.y + at.h + (speed.y < 0 ? tall : 0);
    const shift = `translate(${x.toFixed(2)}px,${(bottom - height).toFixed(2)}px)`;
    style.transform = `${shift} scale(${(at.w + long) / width},${(at.h + tall) / height})`;
  };
}

export function liveCursor(): Cursor | null {
  const left = document.getElementById("cursor");
  if (!matchMedia("(pointer: fine)").matches) {
    left?.remove();
    return null;
  }
  const reduced = still();
  const start = left && carry?.cursor;
  const cursor = block(reduced);
  const draw = painter(cursor);
  const follower = new Follower(start ?? { x: 0, y: 0, w: 0, h: 0 });

  let caret: Caret | null = null;
  let shown = !!start;
  let composing = false;
  let working = false;
  let quiet = false;
  let quietTimer = 0;
  let frame = 0;
  let last = 0;
  /** Where the caret stands, once nothing carries its field any more. */
  let settled: Box | null = null;

  const goal = () => (caret?.field.isConnected && !composing ? (settled ?? caret.box()) : null);

  const show = (on: boolean) => {
    shown = on;
    cursor.toggleAttribute("data-hidden", !on);
  };

  const step = (now: number) => {
    const time = Math.min((now - last) / 1000, 0.6);
    last = now;
    const to = goal();
    if (!to) {
      show(false);
      frame = 0;
      return;
    }
    if (!settled && (reduced || !caret?.isCarried())) settled = to;
    if (!shown) follower.jump(to);
    const moves = !reduced && follower.follow(to, time);
    if (!moves) follower.jump(to);
    draw(follower, to);
    show(true);
    frame = moves || !settled ? requestAnimationFrame(step) : 0;
  };

  const watch = () => {
    settled = null;
    if (frame || (!caret && !shown) || signal.aborted) return;
    last = performance.now();
    frame = requestAnimationFrame(step);
  };
  const fieldSize = new ResizeObserver(watch);

  const mood = () => {
    caret?.field.toggleAttribute("data-block", !composing);
    cursor.toggleAttribute("data-works", working);
    cursor.toggleAttribute("data-blinks", !working && quiet);
  };

  const typed = () => {
    quiet = false;
    clearTimeout(quietTimer);
    quietTimer = window.setTimeout(() => {
      quiet = true;
      mood();
    }, IDLE_MS);
    mood();
    watch();
  };

  const enter = (target: EventTarget | null) => {
    if (!(target instanceof HTMLInputElement) || !target.matches(TYPED)) return;
    if (getComputedStyle(target).direction === "rtl") return;
    caret = new Caret(target);
    fieldSize.observe(target);
    typed();
  };
  const leave = (event: FocusEvent) => {
    if (!caret || event.target !== caret.field) return;
    caret.field.removeAttribute("data-block");
    fieldSize.disconnect();
    caret = null;
    composing = false;
    mood();
    watch();
  };
  const changed = () => {
    if (caret) typed();
  };
  const compose = (event: CompositionEvent) => {
    composing = event.type === "compositionstart";
    mood();
    watch();
  };
  const resized = () => {
    caret?.measureAgain();
    watch();
  };
  const moved = (event: Event) => {
    if (caret && event.target instanceof Element && event.target.contains(caret.field)) watch();
  };

  const listening = new AbortController();
  const { signal } = listening;
  document.addEventListener(MOVES, watch, { signal });
  document.addEventListener("focusin", (event) => enter(event.target), { signal });
  document.addEventListener("focusout", leave, { signal });
  for (const kind of ["input", "keydown", "pointerup", "selectionchange"])
    document.addEventListener(kind, changed, { signal });
  document.addEventListener("compositionstart", compose, { signal });
  document.addEventListener("compositionend", compose, { signal });
  document.addEventListener("animationstart", moved, { signal });
  document.addEventListener("transitionstart", moved, { signal });
  document.addEventListener("scroll", watch, { capture: true, signal });
  window.addEventListener("resize", resized, { signal });
  // The arrival is over. On the first page too, the cursor blinks from here on.
  const arrived = () => document.documentElement.classList.remove("arrive");
  cursor.addEventListener("animationend", arrived, { signal });
  void document.fonts?.ready.then(resized);

  enter(document.activeElement);
  if (shown) draw(follower, follower.at);
  show(shown);
  mood();
  watch();

  return {
    works(on) {
      working = on;
      mood();
    },
    box() {
      const { x, y, w, h } = follower.at;
      return shown ? { x: x - scrollX, y: y - scrollY, w, h } : null;
    },
    destroy() {
      listening.abort();
      fieldSize.disconnect();
      clearTimeout(quietTimer);
      cancelAnimationFrame(frame);
      caret?.field.removeAttribute("data-block");
    },
  };
}
