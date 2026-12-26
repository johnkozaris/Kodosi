import type { Ink } from "@notes/contract";
import { painter, trackPointer } from "../dom";
import {
  inDrawing,
  layer,
  type Nib,
  PAGE,
  type Point,
  pack,
  paintPath,
  preview,
  resize,
  scaleOf,
  strokeId,
  thinned,
  touches,
  unpack,
} from "./ink";
import { ERASERS, type ShapeKind } from "./pens";
import { boxOf, meets, scribbledOut, straightened, strokeBox } from "./shapes";

export const NEW_DRAWING = 240;
const SUBUNITS = 64;
const HOLD_MILLIS = 550;
const HOLD_STRAY = 3;
const PIECE = 32;
const ROUND_STEPS = 36;

/** What a pen draws on: a part of the page, its sheet, and the ink that is there. */
export interface Surface {
  readonly element: HTMLElement;
  readonly svg: SVGSVGElement;
  readonly ink: Ink;
}

type Kind = "handwriting" | "drawing" | "shape";

export function tall(reach: number, limit: number): number {
  const rows = Math.max(1, Math.ceil((reach + NEW_DRAWING / 2) / NEW_DRAWING));
  return Math.min(limit, rows * NEW_DRAWING);
}

export function erases(down: PointerEvent): boolean {
  return down.button === 5 || (down.buttons & 32) !== 0 || (down.buttons & 2) !== 0;
}

function samples(event: PointerEvent, point: (event: PointerEvent) => Point): Point[] {
  const fresh = (event.getCoalescedEvents?.() ?? [])
    .filter((e) => validSample(e, event))
    .map(point);
  return fresh.length ? fresh : [point(event)];
}

function validSample(sample: PointerEvent, source: PointerEvent): boolean {
  return (
    Number.isFinite(sample.clientX) &&
    Number.isFinite(sample.clientY) &&
    (sample.clientX !== 0 || sample.clientY !== 0 || (source.clientX === 0 && source.clientY === 0))
  );
}

function straddles(a: Point, b: Point, p: Point, q: Point): boolean {
  const side = (at: Point) => (b.x - a.x) * (at.y - a.y) - (b.y - a.y) * (at.x - a.x);
  return side(p) * side(q) < 0;
}

function swept(line: readonly Point[], trail: readonly Point[], reach: number): boolean {
  if (trail.some((at) => touches(line, at.x, at.y, reach))) return true;
  if (trail.length < 2) return false;
  if (line.some((at) => touches(trail, at.x, at.y, reach))) return true;
  for (let i = 1; i < trail.length; i++) {
    const a = trail[i - 1]!;
    const b = trail[i]!;
    for (let j = 1; j < line.length; j++) {
      const p = line[j - 1]!;
      const q = line[j]!;
      if (straddles(a, b, p, q) && straddles(p, q, a, b)) return true;
    }
  }
  return false;
}

function eraseBatch(
  ink: Ink,
  batch: readonly Point[],
  radius: number,
  removed: Set<number>,
  hide?: (id: number) => void,
): void {
  const area = boxOf(batch);
  if (!area) return;
  for (const stroke of ink.strokes) {
    if (removed.has(stroke.id)) continue;
    const bounds = strokeBox(stroke);
    const reach = radius + stroke.width / 2;
    if (!bounds || !meets(bounds, area, reach)) continue;
    if (!swept(unpack(stroke), batch, reach)) continue;
    removed.add(stroke.id);
    hide?.(stroke.id);
  }
}

export function erased(
  ink: Ink,
  batch: readonly Point[],
  radius: number = ERASERS[1],
  removed = new Set<number>(),
): Ink | undefined {
  eraseBatch(ink, batch, radius, removed);
  return removed.size
    ? { ...ink, strokes: ink.strokes.filter((stroke) => !removed.has(stroke.id)) }
    : undefined;
}

/** Rubs out what the pen goes over. The drawing hides it until the pen lifts. */
export function rub(
  down: PointerEvent,
  { element, svg, ink }: Surface,
  radius: number,
  done: (ink: Ink | undefined) => void,
): () => void {
  const view = scaleOf(svg);
  const point = (event: PointerEvent) => inDrawing(view, event.clientX, event.clientY, 0);
  const removed = new Set<number>();
  const paths = new Map(
    [...svg.querySelectorAll<SVGPathElement>("path[data-stroke]")].map((path) => [
      Number(path.dataset.stroke),
      path,
    ]),
  );
  const hide = (id: number) => paths.get(id)?.setAttribute("visibility", "hidden");
  const clear = () => {
    for (const id of removed) paths.get(id)?.removeAttribute("visibility");
  };
  let last = point(down);
  eraseBatch(ink, [last], radius, removed, hide);
  return trackPointer(
    element,
    down,
    (event) => {
      const batch = [last, ...samples(event, point)];
      eraseBatch(ink, batch, radius, removed, hide);
      last = batch.at(-1)!;
    },
    clear,
    (up) => done(up ? erased(ink, [last, point(up)], radius, removed) : undefined),
  );
}

export function tooShort(start: Point, end: Point): boolean {
  return Math.hypot(end.x - start.x, end.y - start.y) < 4;
}

/** The sides between these corners. A sample right beside each corner keeps the line straight up to it. */
function sides(corners: readonly Point[]): Point[] {
  return corners.flatMap((end, at) => {
    const start = corners[at - 1];
    if (!start) return end;
    const near = 1 / Math.max(3, Math.hypot(end.x - start.x, end.y - start.y));
    const on = (share: number): Point => ({
      x: start.x + (end.x - start.x) * share,
      y: start.y + (end.y - start.y) * share,
      p: 0,
    });
    return [on(near), on(1 - near), end];
  });
}

export function shapePoints(kind: ShapeKind, start: Point, end: Point): Point[] {
  const at = (x: number, y: number): Point => ({ x, y, p: 0 });
  const [dx, dy] = [end.x - start.x, end.y - start.y];
  const [cx, cy] = [(start.x + end.x) / 2, (start.y + end.y) / 2];
  const [rx, ry] = [Math.abs(dx) / 2, Math.abs(dy) / 2];
  const [from, to, top] = [at(start.x, start.y), at(end.x, end.y), at(cx, cy - ry)];
  switch (kind) {
    case "line":
      return [from, to];
    case "arrow": {
      const length = Math.hypot(dx, dy);
      if (length < 6) return [from, to];
      const angle = Math.atan2(dy, dx);
      const head = Math.min(28, Math.max(12, length * 0.24));
      const wing = (turn: number) =>
        at(end.x - head * Math.cos(angle + turn), end.y - head * Math.sin(angle + turn));
      return sides([from, to, wing(-Math.PI / 6), to, wing(Math.PI / 6)]);
    }
    case "rect":
      return sides([from, at(end.x, start.y), to, at(start.x, end.y), from]);
    case "triangle":
      return sides([top, at(cx + rx, cy + ry), at(cx - rx, cy + ry), top]);
    case "diamond":
      return sides([top, at(cx + rx, cy), at(cx, cy + ry), at(cx - rx, cy), top]);
    case "circle":
      return Array.from({ length: ROUND_STEPS + 1 }, (_, step) => {
        const angle = (step / ROUND_STEPS) * Math.PI * 2;
        return at(cx + Math.cos(angle) * rx, cy + Math.sin(angle) * ry);
      });
  }
}

export function finished(
  ink: Ink,
  points: readonly Point[],
  nib: Nib,
  kind: Kind,
  limit: number,
): Ink {
  if (kind === "drawing" && !nib.tool) {
    const out = new Set(scribbledOut(points, ink.strokes));
    if (out.size) {
      return { ...ink, strokes: ink.strokes.filter((stroke) => !out.has(stroke)) };
    }
  }
  const samples = kind === "drawing" ? thinned(points, 1.5, nib.width) : points;
  const stroke = pack(strokeId(), nib, samples, kind === "drawing" ? 1 : SUBUNITS);
  const reach = strokeBox(stroke)?.bottom ?? 0;
  return {
    ...ink,
    height: Math.max(ink.height, tall(reach, limit)),
    strokes: [...ink.strokes, stroke],
  };
}

/** The line under the pen, on a drawing that grows with it. It goes when the pen lifts. */
function draft({ element, svg, ink }: Surface, nib: Nib, start: Point, draw: () => void) {
  const { limit } = scaleOf(svg);
  const live = preview(pack(0, nib, [start], SUBUNITS));
  layer(svg, nib.tool).append(live);
  let { height } = ink;
  const frame = painter(draw);
  const reach = (y: number) => {
    // The page and a picture stay as tall as they are.
    if (element.dataset.ink !== PAGE) height = Math.max(height, tall(y, limit));
    resize(svg, { ...ink, height });
  };
  reach(start.y);
  return {
    live,
    draw(y: number): void {
      reach(y);
      frame.ask();
    },
    clear(): void {
      frame.stop();
      live.remove();
      resize(svg, ink);
    },
    end: (points: readonly Point[], kind: Kind) =>
      finished({ ...ink, height }, points, nib, kind, limit),
  };
}

export function drawShape(
  down: PointerEvent,
  surface: Surface,
  nib: Nib,
  kind: ShapeKind,
  done: (ink: Ink | undefined) => void,
): () => void {
  const view = scaleOf(surface.svg);
  const point = (event: PointerEvent) => inDrawing(view, event.clientX, event.clientY, 0);
  const start = point(down);
  let end = start;
  const drawn = draft(surface, nib, start, () =>
    paintPath(drawn.live, shapePoints(kind, start, end), nib.width),
  );
  const move = (event: PointerEvent) => {
    end = point(event);
    drawn.draw(end.y);
  };
  return trackPointer(surface.element, down, move, drawn.clear, (up) => {
    end = up ? point(up) : start;
    done(tooShort(start, end) ? undefined : drawn.end(shapePoints(kind, start, end), "shape"));
  });
}

export function drawLine(
  down: PointerEvent,
  surface: Surface,
  nib: Nib,
  { pressed, kind }: { pressed: boolean; kind: "handwriting" | "drawing" },
  done: (ink: Ink | undefined) => void,
): () => void {
  const view = scaleOf(surface.svg);
  const point = (event: PointerEvent) =>
    inDrawing(view, event.clientX, event.clientY, pressed ? event.pressure : 0);
  const points = [point(down)];
  const pieces: SVGPathElement[] = [];
  let painted = 0;
  let ahead: Point[] = [];
  let straight = false;
  let resting = points[0]!;
  let hold: ReturnType<typeof setTimeout> | undefined;
  const drawn = draft(surface, nib, points[0]!, () => {
    if (straight) {
      paintPath(drawn.live, points, nib.width);
      return;
    }
    const known = points.length;
    while (known - painted > PIECE + 1) {
      const piece = drawn.live.cloneNode() as SVGPathElement;
      paintPath(piece, points, nib.width, painted, painted + PIECE + 1);
      drawn.live.before(piece);
      pieces.push(piece);
      painted += PIECE;
    }
    points.push(...ahead);
    paintPath(drawn.live, points, nib.width, painted);
    points.length = known;
  });
  // A pen that rests at the end of a straight line wants it straight.
  const straighten = () => {
    const line = straightened(points);
    if (!line) return;
    straight = true;
    points.splice(0, points.length, ...line);
    for (const piece of pieces.splice(0)) piece.remove();
    painted = 0;
    drawn.draw(points.at(-1)!.y);
  };
  const move = (event: PointerEvent) => {
    const seen = samples(event, point);
    const last = seen.at(-1)!;
    if (straight) points[1] = { ...last, p: points[1]!.p };
    else points.push(...seen);
    if (kind === "drawing" && !straight) {
      ahead = (event.getPredictedEvents?.() ?? [])
        .filter((sample) => validSample(sample, event))
        .map(point);
      if (Math.hypot(last.x - resting.x, last.y - resting.y) > HOLD_STRAY) {
        resting = last;
        clearTimeout(hold);
        hold = setTimeout(straighten, HOLD_MILLIS);
      }
    }
    drawn.draw(last.y);
  };
  const clear = () => {
    clearTimeout(hold);
    for (const piece of pieces) piece.remove();
    drawn.clear();
  };
  return trackPointer(surface.element, down, move, clear, (up) => {
    if (!up) return done(undefined);
    const last = points.at(-1)!;
    const lift = point(up);
    if (lift.x !== last.x || lift.y !== last.y) {
      const tip = { ...lift, p: last.p };
      if (straight) points[1] = tip;
      else points.push(tip);
    }
    done(drawn.end(points, straight ? "shape" : kind));
  });
}
