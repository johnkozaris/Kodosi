import { button } from "@documents/client";
import { say } from "@documents/words";
import { Minus, Plus } from "lucide";
import { commandKey, keys } from "./keyboard";
import { fit, toggle, well } from "./keys";
import { attachMenu, giveTip, type MenuEntry } from "./popover";

export type Fitting = "width" | "page";

type Sizing = Fitting | number;

interface Zoomable {
  area: HTMLElement;
  inset: number;
  fits?(): Record<Fitting, number>;
  scale(scale: number): void;
}

interface Point {
  clientX: number;
  clientY: number;
}

interface GestureEvent extends UIEvent, Point {
  scale: number;
}

const STEPS = [
  0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4,
] as const;
const LEAST = 0.1;
const MOST = 4;
const PINCH_STEP = 100;
const MOST_WHEEL = 25;
const SAME = 0.001;

function stepFrom(scale: number, larger: boolean): number | undefined {
  return larger
    ? STEPS.find((step) => step > scale + SAME)
    : STEPS.findLast((step) => step < scale - SAME);
}

export class Zoom {
  readonly element = well("bar-well bar-zoom", say("Zoom"));
  private readonly view: Zoomable;
  private readonly smaller = fit(toggle(Minus, say("Zoom out"), keys("−")), "narrow");
  private readonly larger = fit(toggle(Plus, say("Zoom in"), keys("+")), "narrow");
  private readonly size = button("bar-zoom-size");
  private readonly start: Sizing;
  private sizing: Sizing;
  private current = 1;
  private pinched = 1;

  constructor(view: Zoomable) {
    this.view = view;
    this.start = view.fits ? "width" : 1;
    this.sizing = this.start;
    this.smaller.addEventListener("click", () => this.step(false));
    this.larger.addEventListener("click", () => this.step(true));
    giveTip(this.size, say("Zoom"));
    attachMenu(this.size, () => this.entries(), "end");
    this.element.append(this.smaller, this.size, this.larger);
    const area = view.area;
    document.addEventListener("keydown", (event) => this.key(event));
    area.addEventListener("wheel", (event) => this.wheel(event), { passive: false });
    area.addEventListener("gesturestart", (event) => {
      event.preventDefault();
      this.pinched = this.current;
    });
    area.addEventListener("gesturechange", (event) => {
      event.preventDefault();
      const pinch = event as GestureEvent;
      this.set(this.pinched * pinch.scale, pinch);
    });
    area.addEventListener("gestureend", (event) => event.preventDefault());
    // Fitting the page can change this same viewport when scrollbars appear.
    new ResizeObserver(() => requestAnimationFrame(() => this.refit())).observe(area);
    this.show();
  }

  private entries(): MenuEntry[] {
    const entry = (label: string, sizing: Sizing) => ({
      label,
      checked: this.sizing === sizing,
      ...(sizing === this.start ? { hint: keys("0") } : {}),
      run: () => this.set(sizing),
    });
    const actual = entry(say("Actual size"), 1);
    if (!this.view.fits) return [actual];
    return [entry(say("Fit width"), "width"), entry(say("Fit page"), "page"), actual];
  }

  refit(): void {
    const area = this.view.area;
    if (area.clientWidth === 0 || area.clientHeight === 0) return;
    const box = area.getBoundingClientRect();
    this.apply(this.scaleOf(this.sizing), { clientX: box.left, clientY: box.top });
  }

  private scaleOf(sizing: Sizing): number {
    const scale =
      typeof sizing === "number" ? sizing : Math.min(1, this.view.fits?.()[sizing] ?? 1);
    return Math.min(MOST, Math.max(LEAST, scale)) || 1;
  }

  private set(sizing: Sizing, at?: Point): void {
    this.sizing = sizing;
    this.apply(this.scaleOf(sizing), at);
  }

  private step(larger: boolean): void {
    const next = stepFrom(this.current, larger);
    if (next !== undefined) this.set(next);
  }

  private apply(scale: number, at?: Point): void {
    const area = this.view.area;
    const before = this.current;
    const box = area.getBoundingClientRect();
    const x = at ? at.clientX - box.left : area.clientWidth / 2;
    const y = at ? at.clientY - box.top : area.clientHeight / 2;
    const { inset } = this.view;
    const left = (area.scrollLeft + x - inset) / before;
    const top = (area.scrollTop + y - inset) / before;
    this.current = scale;
    this.view.scale(scale);
    if (Math.abs(scale - before) > SAME) {
      area.scrollLeft = left * scale + inset - x;
      area.scrollTop = top * scale + inset - y;
    }
    this.show();
  }

  private show(): void {
    const percent = Math.round(this.current * 100);
    this.size.textContent = `${percent}%`;
    this.size.ariaLabel = say("Zoom {percent}%", { percent });
    this.smaller.disabled = stepFrom(this.current, false) === undefined;
    this.larger.disabled = stepFrom(this.current, true) === undefined;
  }

  private key(event: KeyboardEvent): void {
    if (event.defaultPrevented || !commandKey(event)) return;
    if (event.key === "=" || event.key === "+") this.step(true);
    else if (event.key === "-" || event.key === "_") this.step(false);
    else if (event.key === "0") this.set(this.start);
    else return;
    event.preventDefault();
  }

  private wheel(event: WheelEvent): void {
    if (!event.ctrlKey) return;
    event.preventDefault();
    const step = Math.min(MOST_WHEEL, Math.max(-MOST_WHEEL, event.deltaY));
    this.set(this.current * Math.exp(-step / PINCH_STEP), event);
  }
}
