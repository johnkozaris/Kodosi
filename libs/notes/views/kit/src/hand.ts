import type { Color, Ink, Stroke } from "@notes/contract";
import { capture, captureShape, erased, erases, finished, tall, tooShort } from "./drawing";
import type { Editor, Moment } from "./editor";
import {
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
import { drawingId, unchanged } from "./page";
import { DEFAULT_PRESETS, ERASERS, type Mode, nibOf, type ShapeKind } from "./pens";
import { boundsOf, lowest, recolored, shifted } from "./shapes";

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
    const erasing = erases(down) || this.doing === "eraser";
    const lasso = this.doing === "lasso" && !erasing;
    const shaping = this.doing === "shape" && !erasing;
    const monoline = this.doing !== "pen";
    down.preventDefault();
    getSelection()?.removeAllRanges();
    if (this.gesture) return;
    this.unchoose();
    document.documentElement.dataset.drawing = "";
    const finishDrawing = () => {
      delete document.documentElement.dataset.drawing;
    };
    const before = this.editor.now();
    const drawing = this.startDrawing(surface);
    if (!drawing) {
      finishDrawing();
      return;
    }
    this.editor.hold();
    const { id, element, ink } = drawing;
    let over = false;
    const cancel = lasso
      ? loop(down, element, ink, (strokes) => {
          over = true;
          this.gesture = undefined;
          finishDrawing();
          this.choose(id, strokes);
          this.editor.free();
        })
      : shaping
        ? captureShape(down, element, ink, this.nib, this.shapeKind, (drawn) => {
            over = true;
            this.gesture = undefined;
            finishDrawing();
            this.lifted(id, ink, drawn, before);
          })
        : capture(
            down,
            element,
            ink,
            erasing ? undefined : this.nib,
            this.eraserRadius,
            (drawn) => {
              over = true;
              this.gesture = undefined;
              finishDrawing();
              this.lifted(id, ink, drawn, before);
            },
            monoline,
            this.editor.input === "handwriting" ? "handwriting" : "drawing",
          );
    if (!over) {
      this.gesture = {
        cancel: () => {
          finishDrawing();
          cancel();
        },
      };
    } else {
      finishDrawing();
    }
  }

  private startDrawing(element: HTMLElement) {
    const id = element.dataset.ink;
    const svg = inkSheet(element);
    if (!id || !svg) return;
    this.editor.blocks.fill(element);
    const ink = this.visibleInk(id) ?? { height: svg.viewBox.baseVal.height, strokes: [] };
    return { id, ink, element, svg };
  }

  private surface(target: EventTarget | null): HTMLElement | undefined {
    if (this.editor.input === "keyboard") return;
    if (target === this.editor.rest || target === this.editor.root)
      return this.editor.writing.layer;
    if (!(target instanceof Element) || !this.editor.root.contains(target)) return;
    if (target.closest("button, .file-img-bar")) return;
    if (target.closest(".text")) return this.editor.writing.layer;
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
    this.surfaceFor(id)?.focus({ preventScroll: true });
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
    if (!chosen) return [];
    return (
      this.visibleInk(chosen.id)?.strokes.filter((stroke) => chosen.strokes.has(stroke.id)) ?? []
    );
  }

  paint(color: Color | undefined): boolean {
    const { chosen } = this;
    const ink = chosen && this.visibleInk(chosen.id);
    if (!chosen || !ink) return false;
    const kept: number[] = [];
    const strokes = ink.strokes.map((stroke) => {
      if (!chosen.strokes.has(stroke.id)) return stroke;
      const next = stroke.tool === "marker" ? (color ?? stroke.color) : color;
      const painted = next === stroke.color ? stroke : recolored(stroke, next, strokeId());
      kept.push(painted.id);
      return painted;
    });
    this.edit(chosen.id, strokes, kept);
    return true;
  }

  discard(): void {
    const { chosen } = this;
    const ink = chosen && this.visibleInk(chosen.id);
    if (!chosen || !ink) return;
    this.edit(
      chosen.id,
      ink.strokes.filter((stroke) => !chosen.strokes.has(stroke.id)),
      [],
    );
  }

  private duplicate(): void {
    const { chosen } = this;
    const ink = chosen && this.visibleInk(chosen.id);
    if (!chosen || !ink) return;
    const selected = this.selectedStrokes();
    const box = boundsOf(selected);
    if (!box) return;
    const offset = (start: number, end: number, limit: number) =>
      end + 24 <= limit ? 24 : -Math.min(24, Math.max(0, start));
    const dx = offset(box.left, box.right, WIDE);
    const dy = offset(box.top, box.bottom, chosen.id.startsWith("file:") ? ink.height : Infinity);
    const copies = selected.map((stroke) => shifted(stroke, dx, dy, strokeId()));
    this.edit(
      chosen.id,
      [...ink.strokes, ...copies],
      copies.map((stroke) => stroke.id),
    );
  }

  private shift(dx: number, dy: number): void {
    const { chosen } = this;
    const ink = chosen && this.visibleInk(chosen.id);
    if (!chosen || !ink) return;
    const bounds = boundsOf(ink.strokes.filter((stroke) => chosen.strokes.has(stroke.id)));
    if (!bounds) return;
    const x = Math.min(Math.max(dx, Math.min(0, -bounds.left)), Math.max(0, WIDE - bounds.right));
    const bottom = chosen.id.startsWith("file:") ? ink.height : Infinity;
    const y = Math.min(Math.max(dy, Math.min(0, -bounds.top)), Math.max(0, bottom - bounds.bottom));
    if (!Math.round(x) && !Math.round(y)) {
      this.mark();
      return;
    }
    const kept: number[] = [];
    const strokes = ink.strokes.map((stroke) => {
      if (!chosen.strokes.has(stroke.id)) return stroke;
      const moved = shifted(stroke, x, y, strokeId());
      kept.push(moved.id);
      return moved;
    });
    this.edit(chosen.id, strokes, kept);
  }

  private edit(id: string, strokes: readonly Stroke[], kept: readonly number[]): void {
    const ink = this.visibleInk(id);
    if (!ink || !this.editor.writable) return;
    const before = this.editor.now();
    this.chosen = kept.length ? { id, strokes: new Set(kept) } : undefined;
    const height = id.startsWith("file:")
      ? ink.height
      : Math.max(ink.height, tall(lowest(strokes)));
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
