import type { Color, Ink, Stroke } from "@notes/contract";
import { leave } from "../dom";
import type { Editor, Moment } from "../page/editor";
import { drawingId, unchanged } from "../page/page";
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
  bleedOf,
  inDrawing,
  inkSheet,
  type Nib,
  PAGE,
  type Point,
  redraw,
  scaleOf,
  strokeId,
  WIDE,
} from "./ink";
import { Chosen, loop } from "./lasso";
import { DEFAULT_PRESETS, ERASERS, type Mode, nibOf, type ShapeKind } from "./pens";
import { type Box, boundsOf, lowest, recolored, shifted } from "./shapes";

export interface HandHooks {
  erased(): void;
  saveInk(strokes: readonly Stroke[]): void;
}

interface Gesture {
  cancel(): void;
}

interface Hosted {
  readonly id: string;
  readonly ink: Ink;
  readonly before: Moment;
  readonly view: ReturnType<typeof scaleOf>;
  readonly nib: Nib;
  readonly eraserRadius: number;
  readonly mode: Mode;
}

interface Lassoed {
  readonly id: string;
  readonly strokes: ReadonlySet<number>;
}

/** The pen on the page: what it draws, erases and holds in its lasso. */
export class Hand {
  drawWithPointer = false;
  shapeKind: ShapeKind = "line";
  nib: Nib = nibOf("pen", DEFAULT_PRESETS[0]);
  eraserRadius: number = ERASERS[1];
  private doing: Mode = "pen";
  private gesture: Gesture | undefined;
  private hosted: Hosted | undefined;
  private chosen: Lassoed | undefined;
  private marks: Chosen | undefined;
  private readonly editor: Editor;
  private readonly hooks: HandHooks;

  constructor(editor: Editor, hooks: HandHooks) {
    this.editor = editor;
    this.hooks = hooks;
    const { root, rest, writing } = editor;
    for (const surface of [root, rest, writing.layer]) {
      surface.addEventListener("pointerdown", (event) => this.pencil(event));
      surface.addEventListener("touchstart", (event) => this.hold(event), { passive: false });
      surface.addEventListener("click", (event) => {
        if (event.pointerType === "pen" || (this.drawWithPointer && this.surface(event.target)))
          return;
        if (!this.marks?.holds(event.target)) this.unchoose();
      });
    }
  }

  get mode(): Mode {
    return this.doing;
  }

  set mode(mode: Mode) {
    this.doing = mode;
    if (mode !== "lasso") this.unchoose();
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
    if (!surface || !allowed || !this.editor.writable) return;
    if (this.marks?.holds(down.target)) return;
    down.preventDefault();
    getSelection()?.removeAllRanges();
    if (this.gesture) return;
    this.unchoose();
    const before = this.editor.now();
    const drawing = this.startDrawing(surface);
    if (!drawing) return;
    this.editor.hold();
    // The keys for undo are for the ink then. A pen beside the keyboard leaves the text its own.
    if (!this.editor.root.contains(document.activeElement)) leave(document.body);
    const root = document.documentElement;
    root.dataset.drawing = "";
    const over = () => {
      this.gesture = undefined;
      delete root.dataset.drawing;
    };
    const lift = (drawn: Ink | undefined) => {
      over();
      this.lifted(drawing.id, drawing.ink, drawn, before);
    };
    const { doing, nib } = this;
    const kind = this.editor.input === "handwriting" ? "handwriting" : "drawing";
    const begin = () => {
      if (doing === "eraser" || erases(down)) return rub(down, drawing, this.eraserRadius, lift);
      if (doing === "shape") return drawShape(down, drawing, nib, this.shapeKind, lift);
      if (doing !== "lasso")
        return drawLine(down, drawing, nib, { pressed: doing === "pen", kind }, lift);
      return loop(down, drawing, (strokes) => {
        over();
        this.choose(drawing.id, strokes);
        this.editor.free();
      });
    };
    const cancel = begin();
    this.gesture = {
      cancel: () => {
        over();
        cancel();
      },
    };
  }

  private startDrawing(element: HTMLElement): (Surface & { id: string }) | undefined {
    const id = element.dataset.ink;
    const svg = inkSheet(element);
    if (!id || !svg) return;
    this.editor.blocks.fill(element);
    const ink = this.visibleInk(id) ?? { height: svg.viewBox.baseVal.height, strokes: [] };
    return { id, ink, element, svg };
  }

  private surface(target: EventTarget | null): HTMLElement | undefined {
    if (this.editor.input === "keyboard") return;
    const { rest, root, writing } = this.editor;
    // A click that ends a stroke goes to the layer, which had the pointer until then.
    if (target === rest || target === root || target === writing.layer) return writing.layer;
    if (!(target instanceof Element) || !root.contains(target)) return;
    if (target.closest("button, .file-img-bar")) return;
    if (target.closest(".text")) return writing.layer;
    return target.closest<HTMLElement>(".ln[data-ink]") ?? undefined;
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
    if (!surface || !this.editor.writable || this.gesture) return;
    this.unchoose();
    const before = this.editor.now();
    const drawing = this.startDrawing(surface);
    if (!drawing) return;
    this.editor.hold();
    const { id, ink, svg } = drawing;
    this.hosted = {
      id,
      ink,
      before,
      view: scaleOf(svg),
      nib: this.nib,
      eraserRadius: this.eraserRadius,
      mode: this.doing,
    };
    this.gesture = {
      cancel: () => {
        this.hosted = undefined;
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
    const { view, mode, eraserRadius } = hosted;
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
    const kind = straight
      ? "shape"
      : this.editor.input === "handwriting"
        ? "handwriting"
        : "drawing";
    const drawn =
      !line.length || (mode === "shape" && tooShort(line[0]!, line.at(-1)!))
        ? undefined
        : erasing
          ? erased(hosted.ink, line, eraserRadius)
          : finished(hosted.ink, line, hosted.nib, kind, view.limit);
    this.lifted(hosted.id, hosted.ink, drawn, hosted.before);
    if (
      drawn &&
      drawn.strokes.length > hosted.ink.strokes.length &&
      this.visibleInk(hosted.id)?.strokes.at(-1)?.id === drawn.strokes.at(-1)?.id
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
    this.editor.free();
  }

  private lifted(id: string, from: Ink, drawn: Ink | undefined, before: Moment): void {
    if (this.doing === "eraser" && drawn && drawn.strokes.length < from.strokes.length)
      this.hooks.erased();
    this.drew(id, drawn, before);
    this.editor.free();
  }

  private drew(id: string, drawn: Ink | undefined, before: Moment): void {
    if (!drawn) return;
    const overlay = id === PAGE || id.startsWith("file:");
    if (overlay || drawn.strokes.length || drawn.sketch) {
      const ink = id === PAGE ? this.editor.writing.commit(drawn) : drawn;
      const inks = { ...this.editor.inks, [id]: ink };
      if (overlay && !ink.strokes.length && !ink.paper) delete inks[id];
      this.editor.page = { ...this.editor.page, inks };
      if (id !== PAGE) {
        const element = this.surfaceFor(id);
        if (element) this.editor.blocks.fill(element);
        const svg = element && inkSheet(element);
        if (svg) redraw(svg, ink);
        if (!overlay && ink.height !== before.page.inks[id]?.height) this.editor.layoutWriting();
      }
      this.mark();
    } else {
      const line = this.editor.lines.findIndex((other) => drawingId(other) === id);
      if (line < 0) return;
      const lines = this.editor.lines.toSpliced(line, 1);
      const caret = this.editor.caret.typing();
      this.editor.replaceLines(lines);
      this.editor.render();
      if (caret)
        this.editor.caret.put(
          { line: caret.line - (caret.line > line ? 1 : 0), at: caret.at },
          false,
        );
    }
    if (unchanged(before.page, this.editor.page, id)) return;
    this.editor.typing.pause();
    this.editor.remember(before);
    this.editor.changed();
  }

  private choose(id: string, strokes: readonly number[]): void {
    this.chosen = strokes.length ? { id, strokes: new Set(strokes) } : undefined;
    this.mark();
    if (!this.chosen) return;
    getSelection()?.removeAllRanges();
    leave(document.body);
  }

  unchoose(): boolean {
    if (!this.chosen) return false;
    this.chosen = undefined;
    this.mark();
    return true;
  }

  mark(): void {
    this.marks?.clear();
    this.marks = undefined;
    this.editor.writing.pinned = undefined;
    const { chosen } = this;
    if (!chosen) return;
    const element = this.surfaceFor(chosen.id);
    const ink = this.visibleInk(chosen.id);
    const strokes = new Set(
      ink?.strokes.filter((stroke) => chosen.strokes.has(stroke.id)).map((stroke) => stroke.id),
    );
    if (!element || element.dataset.ink !== chosen.id || !ink || !strokes.size) {
      this.chosen = undefined;
      return;
    }
    this.chosen = { id: chosen.id, strokes };
    if (chosen.id === PAGE) this.editor.writing.pinned = strokes;
    this.editor.blocks.fill(element);
    this.marks = new Chosen(element, ink, strokes, {
      moved: (dx, dy) => this.shift(dx, dy),
      duplicate: () => this.duplicate(),
      save: this.hooks.saveInk,
      removed: () => this.discard(),
    });
  }

  selectedStrokes(): Stroke[] {
    const { chosen } = this;
    const ink = chosen && this.visibleInk(chosen.id);
    return ink ? ink.strokes.filter((stroke) => chosen.strokes.has(stroke.id)) : [];
  }

  /** Where on the page the lasso holds something, in the units of its ink. */
  get selection(): Box | undefined {
    const { chosen } = this;
    const box = boundsOf(this.selectedStrokes());
    const surface = chosen && this.surfaceFor(chosen.id);
    if (!box || !surface || chosen.id === PAGE) return box;
    const page = this.editor.writing.layer.getBoundingClientRect();
    const { left, top, width } = surface.getBoundingClientRect();
    const x = (at: number) => ((left - page.left) * WIDE + at * width) / page.width;
    const y = (at: number) => ((top - page.top) * WIDE + at * width) / page.width;
    return { left: x(box.left), top: y(box.top), right: x(box.right), bottom: y(box.bottom) };
  }

  /** Says no when the lasso holds nothing that could take a color. */
  paint(color: Color | undefined): boolean {
    return this.remake((stroke) => {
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
    const ink = chosen && this.visibleInk(chosen.id);
    const selected = this.selectedStrokes();
    const box = boundsOf(selected);
    if (!ink || !box) return;
    const offset = (start: number, end: number, limit: number, bleed = 0) =>
      end + 24 <= limit + bleed ? 24 : -Math.min(24, Math.max(0, start + bleed));
    const dx = offset(box.left, box.right, WIDE, bleedOf(chosen.id));
    const dy = offset(box.top, box.bottom, this.bottom(chosen.id, ink));
    const copies = selected.map((stroke) => shifted(stroke, dx, dy, strokeId()));
    this.edit(chosen.id, [...ink.strokes, ...copies], copies);
  }

  private shift(dx: number, dy: number): void {
    const { chosen } = this;
    const ink = chosen && this.visibleInk(chosen.id);
    const box = boundsOf(this.selectedStrokes());
    if (!ink || !box) return;
    const within = (by: number, start: number, end: number, limit: number, bleed = 0) =>
      Math.min(Math.max(by, Math.min(0, -bleed - start)), Math.max(0, limit + bleed - end));
    const x = within(dx, box.left, box.right, WIDE, bleedOf(chosen.id));
    const y = within(dy, box.top, box.bottom, this.bottom(chosen.id, ink));
    if (Math.round(x) || Math.round(y)) this.remake((stroke) => shifted(stroke, x, y, strokeId()));
    else this.mark();
  }

  /** A picture has an end. A drawing and the page grow. */
  private bottom(id: string, ink: Ink): number {
    return id.startsWith("file:") ? ink.height : Infinity;
  }

  /** Makes something else of the strokes in the lasso, which then holds that. */
  private remake(how: (stroke: Stroke) => Stroke | undefined): boolean {
    const { chosen } = this;
    const ink = chosen && this.visibleInk(chosen.id);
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
    const ink = this.visibleInk(id);
    if (!ink || !this.editor.writable) return;
    const before = this.editor.now();
    this.chosen = held.length
      ? { id, strokes: new Set(held.map((stroke) => stroke.id)) }
      : undefined;
    const height = Math.max(ink.height, tall(lowest(strokes), this.bottom(id, ink)));
    this.drew(id, { ...ink, height, strokes: [...strokes] }, before);
  }

  private visibleInk(id: string): Ink | undefined {
    return id === PAGE ? this.editor.writing.ink : this.editor.inks[id];
  }

  private surfaceFor(id: string): HTMLElement | undefined {
    if (id === PAGE) return this.editor.writing.layer;
    return this.editor.lineAt(this.editor.lines.findIndex((line) => drawingId(line) === id));
  }
}
