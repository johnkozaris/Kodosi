import { make } from "../dom";
import type { Hand } from "./hand";
import { reachOf, WIDE } from "./ink";
import type { Pad } from "./pad";
import type { InHand } from "./pens";

export interface InkHost {
  readonly penFirst: boolean;
  update(state: string): void;
}

interface Parts {
  readonly pad: Pad;
  readonly hand: Hand;
  /** What the person took. */
  inHand(): InHand;
  readonly scroll: HTMLElement;
  /** Where the pen does not draw: what floats over the paper, and what on it is for the keyboard. */
  apart(): Iterable<Element>;
  covered?(): boolean;
}

type Rect = readonly [number, number, number, number];

function rectOf(box: DOMRect): Rect {
  const round = (value: number) => Math.round(value * 10) / 10;
  return [round(box.left), round(box.top), round(box.width), round(box.height)];
}

function within(box: DOMRect, view: DOMRect): DOMRect | undefined {
  const left = Math.max(box.left, view.left);
  const top = Math.max(box.top, view.top);
  const right = Math.min(box.right, view.right);
  const bottom = Math.min(box.bottom, view.bottom);
  return right > left && bottom > top
    ? new DOMRect(left, top, right - left, bottom - top)
    : undefined;
}

function argb(style: CSSStyleDeclaration): number {
  const [red = 0, green = 0, blue = 0] = (style.color.match(/[\d.]+/g) ?? []).map(Number);
  const alpha = Math.round(Number(style.opacity) * 255);
  return (alpha << 24) | (red << 16) | (green << 8) | blue;
}

export class Handover {
  private readonly host: InkHost;
  private readonly parts: Parts;
  private readonly probe = make("span", "probe");
  private sent = "";
  private waiting = false;
  private painted = 0;

  constructor(host: InkHost, parts: Parts) {
    this.host = host;
    this.parts = parts;
    document.body.append(this.probe);
    parts.scroll.addEventListener("scroll", () => this.update(), { passive: true });
    const resize = new ResizeObserver(() => this.update());
    resize.observe(document.documentElement);
    resize.observe(parts.scroll);
    resize.observe(parts.pad.layer);
  }

  resume(): void {
    this.sent = "";
    this.update();
  }

  /** What is on the paper changed without the pen, so the screen of the pen starts from it again. */
  refresh(): void {
    this.painted++;
    this.update();
  }

  update(): void {
    if (this.waiting) return;
    this.waiting = true;
    queueMicrotask(() => {
      this.waiting = false;
      this.publish();
    });
  }

  private publish(): void {
    const state = JSON.stringify(this.state());
    if (state === this.sent) return;
    this.sent = state;
    this.host.update(state);
  }

  down(x: number, y: number): void {
    this.parts.hand.penDown(x, y);
  }

  up(flat: readonly number[], straight: boolean, erasing: boolean): true | Rect | undefined {
    const result = this.parts.hand.penUp(flat, straight, erasing);
    return result === true || !result ? result : rectOf(result);
  }

  private state(): object {
    const { pad, scroll } = this.parts;
    if (
      document.documentElement.dataset.shown === undefined ||
      !pad.takesInk ||
      this.parts.covered?.() ||
      scroll.closest("[inert]")
    ) {
      return { areas: [] };
    }
    const page = pad.layer.getBoundingClientRect();
    const unit = page.width / WIDE;
    const reach = reachOf(pad.layer.dataset.ink, page.height);
    const [left, top] = [page.left + reach.left * unit, page.top + reach.top * unit];
    const paper = new DOMRect(left, top, (reach.right - reach.left) * unit, page.bottom - top);
    const area = within(paper, scroll.getBoundingClientRect());
    if (!area) return { areas: [] };
    const holes: Rect[] = [];
    for (const other of this.parts.apart()) {
      const seen = within(other.getBoundingClientRect(), area);
      if (seen) holes.push(rectOf(seen));
    }
    const { nib, mode, shape, eraserRadius } = this.parts.inHand();
    this.probe.dataset.tool = nib.tool ?? "pen";
    if (nib.color) this.probe.dataset.color = nib.color;
    else delete this.probe.dataset.color;
    return {
      areas: [rectOf(area)],
      holes,
      scale: devicePixelRatio,
      unit,
      width: nib.width,
      eraserWidth: 2 * eraserRadius,
      paint: this.painted,
      tool: mode === "shape" ? shape : mode,
      color: mode === "eraser" ? 0xff000000 : argb(getComputedStyle(this.probe)),
    };
  }
}
