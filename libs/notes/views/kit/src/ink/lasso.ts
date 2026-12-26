import type { Color, Stroke } from "@notes/contract";
import { leave, painter, trackPointer } from "../dom";
import { Chosen } from "./chosen";
import { type Surface, tall } from "./drawing";
import { inDrawing, PAGE, type Point, reachOf, scaleOf, strokeId, WIDE } from "./ink";
import type { Pad } from "./pad";
import { type Box, boundsOf, lassoed, lowest, recolored, shifted } from "./shapes";

const SVG = "http://www.w3.org/2000/svg";

export interface LassoHooks {
  saveInk(strokes: readonly Stroke[]): void;
  /** Asks an agent about what the lasso holds. */
  askAboutInk(): void;
  /** The lasso holds something else now, or nothing. */
  selectionChanged(): void;
}

interface Held {
  readonly id: string;
  readonly strokes: ReadonlySet<number>;
}

export function loop(
  down: PointerEvent,
  { element, svg, ink }: Surface,
  done: (chosen: number[]) => void,
): () => void {
  const view = scaleOf(svg);
  const point = (event: PointerEvent): Point => inDrawing(view, event.clientX, event.clientY, 0);
  const points: Point[] = [point(down)];
  const line = document.createElementNS(SVG, "g");
  line.classList.add("loop");
  svg.append(line);
  let drawn = 0;
  const frame = painter(() => {
    const piece = points.slice(Math.max(0, drawn - 1));
    drawn = points.length;
    if (piece.length < 2) return;
    const part = document.createElementNS(SVG, "polyline");
    part.setAttribute(
      "points",
      piece.map((at) => `${Math.round(at.x)},${Math.round(at.y)}`).join(" "),
    );
    line.append(part);
  });
  const move = (event: PointerEvent) => {
    const fresh = (event.getCoalescedEvents?.() ?? []).map(point);
    points.push(...(fresh.length ? fresh : [point(event)]));
    frame.ask();
  };
  const clear = () => {
    frame.stop();
    line.remove();
  };
  return trackPointer(element, down, move, clear, (up) => {
    if (!up) return done([]);
    points.push(point(up));
    done(lassoed(ink.strokes, points).map((stroke) => stroke.id));
  });
}

/** What the lasso holds on its pad, and what becomes of that. */
export class Lasso {
  private chosen: Held | undefined;
  private marks: Chosen | undefined;
  private readonly pad: Pad;
  private readonly hooks: LassoHooks;

  constructor(pad: Pad, hooks: LassoHooks) {
    this.pad = pad;
    this.hooks = hooks;
  }

  /** Whether it holds something in this drawing, or on the page. */
  holds(id: string | undefined): boolean {
    return this.chosen !== undefined && this.chosen.id === id;
  }

  /** Whether this is its frame, or one of its keys. */
  has(target: EventTarget | null): boolean {
    return this.marks?.holds(target) === true;
  }

  hasKey(target: EventTarget | null): boolean {
    return this.marks?.controls(target) === true;
  }

  cancelDrag(): void {
    this.marks?.cancelDrag();
  }

  /** Lets go of what it holds. The next time that the pad shows its ink says so. */
  drop(): void {
    this.chosen = undefined;
  }

  choose(id: string, strokes: readonly number[]): void {
    this.chosen = strokes.length ? { id, strokes: new Set(strokes) } : undefined;
    this.mark();
    if (!this.chosen) return;
    getSelection()?.removeAllRanges();
    leave(document.body);
    this.hooks.selectionChanged();
  }

  /** Says no when it holds nothing. */
  release(): boolean {
    if (!this.chosen) return false;
    this.chosen = undefined;
    this.mark();
    this.hooks.selectionChanged();
    return true;
  }

  /** Shows again what it holds, because the pad shows its ink anew. */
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

  get strokes(): Stroke[] {
    const { chosen } = this;
    const ink = chosen && this.pad.ink(chosen.id);
    return ink ? ink.strokes.filter((stroke) => chosen.strokes.has(stroke.id)) : [];
  }

  /** Where that is on the page, in the units of its ink. */
  get box(): Box | undefined {
    const { chosen } = this;
    const box = boundsOf(this.strokes);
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

  /** Says no when it holds nothing. */
  discard(): boolean {
    return this.remake(() => undefined);
  }

  private duplicate(): void {
    const { chosen } = this;
    const ink = chosen && this.pad.ink(chosen.id);
    const selected = this.strokes;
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
    const box = boundsOf(this.strokes);
    if (!ink || !box) return;
    const reach = reachOf(chosen.id, ink.height);
    const within = (by: number, start: number, end: number, from: number, to: number) =>
      Math.min(Math.max(by, Math.min(0, from - start)), Math.max(0, to - end));
    const x = within(dx, box.left, box.right, reach.left, reach.right);
    const y = within(dy, box.top, box.bottom, reach.top, reach.bottom);
    if (Math.round(x) || Math.round(y)) this.remake((stroke) => shifted(stroke, x, y, strokeId()));
    else this.mark();
  }

  /** Makes something else of the strokes, and then holds that. */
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
