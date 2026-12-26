import type { Ink, Mark, Stroke } from "@notes/contract";
import { say } from "@notes/words";
import { make } from "../dom";
import { redraw, sheet, WIDE } from "../ink/ink";
import type { Pad, Step } from "../ink/pad";

/** Ink on a picture ends where the picture does. */
const SHOWN = "file:shown";

/** What the hand drew, and what it took off. */
type Drew = (add: readonly Stroke[], off: readonly Mark[]) => void;

/** What people mark, as the pen has it: one drawing from edge to edge. */
export class MarkPad implements Pad {
  readonly layer = make("div", "page-ink");
  readonly takesInk = true;
  /** Whoever scribbles over something crosses it out. So a line is a line, whatever it looks like. */
  readonly writesOnly = true;
  private readonly ground: HTMLElement;
  private readonly svg: SVGSVGElement;
  private readonly drew: Drew;
  private shown: Ink = { height: WIDE, strokes: [] };
  private marks: readonly Mark[] = [];

  constructor(ground: HTMLElement, drew: Drew) {
    this.ground = ground;
    this.drew = drew;
    this.svg = sheet(this.shown);
    this.layer.dataset.ink = SHOWN;
    this.layer.setAttribute("role", "group");
    this.layer.setAttribute("aria-label", say("Ink"));
    this.layer.append(this.svg);
    ground.append(this.layer);
  }

  show(marks: Mark[], height: number): void {
    this.marks = marks;
    this.shown = { height, strokes: marks };
    redraw(this.svg, this.shown);
  }

  surface(target: Element): HTMLElement | undefined {
    return this.ground.contains(target) ? this.layer : undefined;
  }

  element(): HTMLElement {
    return this.layer;
  }

  ink(): Ink {
    return this.shown;
  }

  pin(): void {}

  /** Others can draw meanwhile, so only what the hand did itself counts. */
  begin(): Step {
    const before = this.marks;
    return {
      put: (_, { strokes }) => {
        const [had, has] = [new Set<Stroke>(before), new Set(strokes)];
        const add = strokes.filter((stroke) => !had.has(stroke));
        const off = before.filter((mark) => !has.has(mark));
        this.drew(add, off);
      },
      over: () => {},
    };
  }
}
