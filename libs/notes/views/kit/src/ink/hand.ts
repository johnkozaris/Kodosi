import type { Color, Ink, Stroke } from "@notes/contract";
import { leave } from "../dom";
import {
  drawLine,
  drawShape,
  erased,
  erases,
  finished,
  rub,
  type Surface,
  tall,
  tooShort,
} from "./drawing";
import {
  inDrawing,
  inkSheet,
  onPaper,
  PAGE,
  type Point,
  reachOf,
  scaleOf,
  strokeId,
  WIDE,
} from "./ink";
import { Chosen, loop } from "./lasso";
import type { Pad, Step } from "./pad";
import type { InHand } from "./pens";
import { type Box, boundsOf, lowest, recolored, shifted } from "./shapes";

export interface HandHooks {
  /** What the person took. */
  inHand(): InHand;
  erased(): void;
  saveInk(strokes: readonly Stroke[]): void;
  /** Asks an agent about what the lasso holds. */
  askAboutInk(): void;
  /** The lasso holds something else now, or nothing. */
  selectionChanged(): void;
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

interface Lassoed {
  readonly id: string;
  readonly strokes: ReadonlySet<number>;
}

/** The pen on its pad: what it draws, erases and holds in its lasso. */
export class Hand {
  drawWithPointer = false;
  private gesture: Gesture | undefined;
  private hosted: Hosted | undefined;
  private chosen: Lassoed | undefined;
  private marks: Chosen | undefined;
  private readonly pad: Pad;
  private readonly hooks: HandHooks;

  constructor(pad: Pad, hooks: HandHooks) {
    this.pad = pad;
    this.hooks = hooks;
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
      if (!this.marks?.holds(event.target)) this.unchoose();
    });
  }

  get busy(): boolean {
    return this.gesture !== undefined;
  }

  /** Lets go of what the lasso holds. The next drawing of the page shows it. */
  drop(): void {
    this.chosen = undefined;
  }

  /** Whether the lasso holds something in this block, or on the page. */
  holds(id: string | undefined): boolean {
    return this.chosen !== undefined && this.chosen.id === id;
  }

  private pencil(down: PointerEvent): void {
    const surface = this.surface(down.target);
    const allowed = down.pointerType === "pen" || (this.drawWithPointer && down.button === 0);
    if (!surface || !allowed || this.marks?.holds(down.target)) return;
    down.preventDefault();
    getSelection()?.removeAllRanges();
    if (this.gesture) return;
    this.unchoose();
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
      if (mode !== "lasso")
        return drawLine(down, drawing, nib, { pressed: mode === "pen", kind }, lift);
      return loop(down, drawing, (strokes) => {
        ended();
        this.choose(drawing.id, strokes);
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
    if (this.marks?.controls(event.target)) return;
    const moving = this.marks?.holds(event.target);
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
    this.unchoose();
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
    this.marks?.cancelDrag();
    this.abandon();
  }

  abandon(): void {
    const { gesture } = this;
    if (!gesture) return;
    this.gesture = undefined;
    gesture.cancel();
  }

  private lifted({ id, ink }: Drawing, drawn: Ink | undefined, step: Step): void {
    if (drawn && drawn.strokes.length < ink.strokes.length) this.hooks.erased();
    if (drawn) step.put(id, drawn);
    step.over();
  }

  private choose(id: string, strokes: readonly number[]): void {
    this.chosen = strokes.length ? { id, strokes: new Set(strokes) } : undefined;
    this.mark();
    if (!this.chosen) return;
    getSelection()?.removeAllRanges();
    leave(document.body);
    this.hooks.selectionChanged();
  }

  unchoose(): boolean {
    if (!this.chosen) return false;
    this.chosen = undefined;
    this.mark();
    this.hooks.selectionChanged();
    return true;
  }

  /** Shows again what the lasso holds, because the pad shows its ink anew. */
  mark(): void {
    this.marks?.clear();
    this.marks = undefined;
    this.pad.pin(undefined);
    const { chosen } = this;
    if (!chosen) return;
    const element = this.pad.element(chosen.id);
    const ink = this.pad.ink(chosen.id);
    const strokes = new Set(
      ink?.strokes.filter((stroke) => chosen.strokes.has(stroke.id)).map((stroke) => stroke.id),
    );
    if (!element || element.dataset.ink !== chosen.id || !ink || !strokes.size) {
      this.chosen = undefined;
      return;
    }
    this.chosen = { id: chosen.id, strokes };
    if (chosen.id === PAGE) this.pad.pin(strokes);
    this.marks = new Chosen(element, ink, strokes, {
      moved: (dx, dy) => this.shift(dx, dy),
      duplicate: () => this.duplicate(),
      paint: (color) => this.paint(color),
      save: this.hooks.saveInk,
      remove: () => this.discard(),
      ask: () => this.hooks.askAboutInk(),
    });
  }

  selectedStrokes(): Stroke[] {
    const { chosen } = this;
    const ink = chosen && this.pad.ink(chosen.id);
    return ink ? ink.strokes.filter((stroke) => chosen.strokes.has(stroke.id)) : [];
  }

  /** Where on the page the lasso holds something, in the units of its ink. */
  get selection(): Box | undefined {
    const { chosen } = this;
    const box = boundsOf(this.selectedStrokes());
    const surface = chosen && this.pad.element(chosen.id);
    if (!box || !surface || chosen.id === PAGE) return box;
    const page = this.pad.layer.getBoundingClientRect();
    const { left, top, width } = surface.getBoundingClientRect();
    const x = (at: number) => ((left - page.left) * WIDE + at * width) / page.width;
    const y = (at: number) => ((top - page.top) * WIDE + at * width) / page.width;
    return { left: x(box.left), top: y(box.top), right: x(box.right), bottom: y(box.bottom) };
  }

  private paint(color: Color | undefined): void {
    this.remake((stroke) => {
      const next = stroke.tool === "marker" ? (color ?? stroke.color) : color;
      return next === stroke.color ? stroke : recolored(stroke, next, strokeId());
    });
  }

  /** Says no when the lasso holds nothing. */
  discard(): boolean {
    return this.remake(() => undefined);
  }

  private duplicate(): void {
    const { chosen } = this;
    const ink = chosen && this.pad.ink(chosen.id);
    const selected = this.selectedStrokes();
    const box = boundsOf(selected);
    if (!ink || !box) return;
    const reach = reachOf(chosen.id, ink.height);
    const offset = (start: number, end: number, from: number, to: number) =>
      end + 24 <= to ? 24 : -Math.min(24, Math.max(0, start - from));
    const dx = offset(box.left, box.right, reach.left, reach.right);
    const dy = offset(box.top, box.bottom, reach.top, reach.bottom);
    const copies = selected.map((stroke) => shifted(stroke, dx, dy, strokeId()));
    this.edit(chosen.id, [...ink.strokes, ...copies], copies);
  }

  private shift(dx: number, dy: number): void {
    const { chosen } = this;
    const ink = chosen && this.pad.ink(chosen.id);
    const box = boundsOf(this.selectedStrokes());
    if (!ink || !box) return;
    const reach = reachOf(chosen.id, ink.height);
    const within = (by: number, start: number, end: number, from: number, to: number) =>
      Math.min(Math.max(by, Math.min(0, from - start)), Math.max(0, to - end));
    const x = within(dx, box.left, box.right, reach.left, reach.right);
    const y = within(dy, box.top, box.bottom, reach.top, reach.bottom);
    if (Math.round(x) || Math.round(y)) this.remake((stroke) => shifted(stroke, x, y, strokeId()));
    else this.mark();
  }

  /** Makes something else of the strokes in the lasso, which then holds that. */
  private remake(how: (stroke: Stroke) => Stroke | undefined): boolean {
    const { chosen } = this;
    const ink = chosen && this.pad.ink(chosen.id);
    if (!ink) return false;
    const made: Stroke[] = [];
    const strokes = ink.strokes.flatMap((stroke) => {
      if (!chosen.strokes.has(stroke.id)) return stroke;
      const next = how(stroke);
      if (next) made.push(next);
      return next ?? [];
    });
    this.edit(chosen.id, strokes, made);
    return true;
  }

  private edit(id: string, strokes: readonly Stroke[], held: readonly Stroke[]): void {
    const ink = this.pad.ink(id);
    if (!ink || !this.pad.takesInk) return;
    const step = this.pad.begin();
    this.chosen = held.length
      ? { id, strokes: new Set(held.map((stroke) => stroke.id)) }
      : undefined;
    const height = Math.max(ink.height, tall(lowest(strokes), reachOf(id, ink.height).bottom));
    step.put(id, { ...ink, height, strokes: [...strokes] });
    step.over();
  }
}
