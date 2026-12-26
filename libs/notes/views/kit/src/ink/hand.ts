import type { Ink } from "@notes/contract";
import { leave } from "../dom";
import {
  drawLine,
  drawShape,
  erased,
  erases,
  finished,
  rub,
  type Surface,
  tooShort,
} from "./drawing";
import { inDrawing, inkSheet, onPaper, type Point, scaleOf } from "./ink";
import { type Lasso, loop } from "./lasso";
import type { Pad, Step } from "./pad";
import type { InHand } from "./pens";
import { boundsOf } from "./shapes";

export interface HandHooks {
  /** What the person took. */
  inHand(): InHand;
  erased?(): void;
}

interface Gesture {
  cancel(): void;
}

interface Drawing extends Surface {
  readonly id: string;
}

interface Hosted extends Drawing {
  readonly step: Step;
  readonly view: ReturnType<typeof scaleOf>;
  readonly tool: InHand;
}

/** The pen on its pad: what it draws and rubs out. */
export class Hand {
  drawWithPointer = false;
  private gesture: Gesture | undefined;
  private hosted: Hosted | undefined;
  private readonly pad: Pad;
  private readonly hooks: HandHooks;
  private readonly lasso: Lasso | undefined;

  constructor(pad: Pad, hooks: HandHooks, lasso?: Lasso) {
    this.pad = pad;
    this.hooks = hooks;
    this.lasso = lasso;
  }

  /** The pen writes anywhere in this element, also beside the words and above them. */
  watch(scroller: HTMLElement): void {
    scroller.addEventListener("pointerdown", (event) => {
      const onScrollbar = event.target === scroller && event.offsetX >= scroller.clientWidth;
      if (!onScrollbar) this.pencil(event);
    });
    scroller.addEventListener("touchstart", (event) => this.hold(event), { passive: false });
    scroller.addEventListener("click", (event) => {
      if (event.pointerType === "pen" || (this.drawWithPointer && this.surface(event.target)))
        return;
      if (!this.lasso?.has(event.target)) this.lasso?.release();
    });
  }

  get busy(): boolean {
    return this.gesture !== undefined;
  }

  private pencil(down: PointerEvent): void {
    const { lasso } = this;
    const surface = this.surface(down.target);
    const allowed = down.pointerType === "pen" || (this.drawWithPointer && down.button === 0);
    if (!surface || !allowed || lasso?.has(down.target)) return;
    down.preventDefault();
    getSelection()?.removeAllRanges();
    if (this.gesture) return;
    lasso?.release();
    const drawing = this.drawingOn(surface);
    if (!drawing) return;
    const { mode, nib, shape, eraserRadius } = this.hooks.inHand();
    const rubs = mode === "eraser" || erases(down);
    if (!rubs && mode !== "lasso" && !onPaper(drawing.svg, down)) return;
    const step = this.pad.begin();
    // The keys for undo are for the ink then. A pen beside the keyboard leaves the text its own.
    if (!this.pad.layer.parentElement?.contains(document.activeElement)) leave(document.body);
    const root = document.documentElement;
    root.dataset.drawing = "";
    const ended = () => {
      this.gesture = undefined;
      delete root.dataset.drawing;
    };
    const lift = (drawn: Ink | undefined) => {
      ended();
      this.lifted(drawing, drawn, step);
    };
    const kind = this.pad.writesOnly ? "handwriting" : "drawing";
    const begin = () => {
      if (rubs) return rub(down, drawing, eraserRadius, lift);
      if (mode === "shape") return drawShape(down, drawing, nib, shape, lift);
      if (mode !== "lasso" || !lasso)
        return drawLine(down, drawing, nib, { pressed: mode === "pen", kind }, lift);
      return loop(down, drawing, (strokes) => {
        ended();
        lasso.choose(drawing.id, strokes);
        step.over();
      });
    };
    const cancel = begin();
    this.gesture = {
      cancel: () => {
        ended();
        cancel();
        step.over();
      },
    };
  }

  private drawingOn(element: HTMLElement): Drawing | undefined {
    const id = element.dataset.ink;
    const svg = inkSheet(element);
    if (!id || !svg) return;
    const ink = this.pad.ink(id) ?? { height: svg.viewBox.baseVal.height, strokes: [] };
    return { id, ink, element, svg };
  }

  private surface(target: EventTarget | null): HTMLElement | undefined {
    return target instanceof Element ? this.pad.surface(target) : undefined;
  }

  private hold(event: TouchEvent): void {
    if (this.lasso?.hasKey(event.target)) return;
    const moving = this.lasso?.has(event.target);
    if (!moving && !this.surface(event.target)) return;
    const pencil = [...event.changedTouches].some(
      (touch) => "touchType" in touch && touch.touchType === "stylus",
    );
    if ((pencil || this.drawWithPointer || this.gesture || moving) && event.cancelable)
      event.preventDefault();
  }

  penDown(x: number, y: number): void {
    const surface = this.surface(document.elementFromPoint(x, y));
    if (!surface || this.gesture) return;
    this.lasso?.release();
    const drawing = this.drawingOn(surface);
    if (!drawing) return;
    const step = this.pad.begin();
    this.hosted = { ...drawing, step, view: scaleOf(drawing.svg), tool: this.hooks.inHand() };
    this.gesture = {
      cancel: () => {
        this.hosted = undefined;
        step.over();
      },
    };
  }

  penUp(
    samples: readonly number[],
    straight: boolean,
    erasing: boolean,
  ): true | DOMRect | undefined {
    const { hosted } = this;
    if (!hosted) return;
    [this.hosted, this.gesture] = [undefined, undefined];
    const { view, tool } = hosted;
    const { mode, nib, eraserRadius } = tool;
    const line: Point[] = [];
    for (let at = 0; view.scale && at + 2 < samples.length; at += 3) {
      line.push(
        inDrawing(
          view,
          samples[at]! / 100,
          samples[at + 1]! / 100,
          mode === "pen" ? samples[at + 2]! / 1000 : 0,
        ),
      );
    }
    const kind = straight ? "shape" : this.pad.writesOnly ? "handwriting" : "drawing";
    const drawn =
      !line.length || (mode === "shape" && tooShort(line[0]!, line.at(-1)!))
        ? undefined
        : erasing
          ? erased(hosted.ink, line, eraserRadius)
          : finished(hosted.ink, line, nib, kind, view.reach.bottom);
    this.lifted(hosted, drawn, hosted.step);
    if (
      drawn &&
      drawn.strokes.length > hosted.ink.strokes.length &&
      this.pad.ink(hosted.id)?.strokes.at(-1)?.id === drawn.strokes.at(-1)?.id
    )
      return true;
    if (!drawn || drawn.strokes.length >= hosted.ink.strokes.length) return;
    const kept = new Set(drawn.strokes);
    const removed = boundsOf(hosted.ink.strokes.filter((stroke) => !kept.has(stroke)));
    if (!removed) return;
    return new DOMRect(
      view.box.left + (removed.left - eraserRadius) / view.scale,
      view.box.top + (removed.top - eraserRadius) / view.scale,
      (removed.right - removed.left + 2 * eraserRadius) / view.scale,
      (removed.bottom - removed.top + 2 * eraserRadius) / view.scale,
    );
  }

  penCancel(): void {
    this.lasso?.cancelDrag();
    this.abandon();
  }

  abandon(): void {
    const { gesture } = this;
    if (!gesture) return;
    this.gesture = undefined;
    gesture.cancel();
  }

  private lifted({ id, ink }: Drawing, drawn: Ink | undefined, step: Step): void {
    if (drawn && drawn.strokes.length < ink.strokes.length) this.hooks.erased?.();
    if (drawn) step.put(id, drawn);
    step.over();
  }
}
