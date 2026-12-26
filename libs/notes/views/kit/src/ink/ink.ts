import type { Color, Ink, SketchPath, Stroke, Tool } from "@notes/contract";
import type { Box } from "./shapes";

export const WIDE = 1000;
/** How far ink on the page can run past the words, on each side. */
export const BLEED = 150;
/** How far it can run above the first line, where the head of the page is. */
const ABOVE = 300;
export const PAGE = "page:";

export interface Point {
  readonly x: number;
  readonly y: number;
  readonly p: number;
}

const MOST_PRESSURE = 255;

export function firstY(stroke: Stroke): number {
  return (stroke.points[1] ?? 0) / (stroke.subunits ?? 1);
}

export function unpack(stroke: Stroke): readonly Point[] {
  const points: Point[] = [];
  const subunits = stroke.subunits ?? 1;
  let x = 0;
  let y = 0;
  for (let at = 0; at + 2 < stroke.points.length; at += 3) {
    x += stroke.points[at] ?? 0;
    y += stroke.points[at + 1] ?? 0;
    points.push({
      x: x / subunits,
      y: y / subunits,
      p: (stroke.points[at + 2] ?? 0) / MOST_PRESSURE,
    });
  }
  return points;
}

export interface Nib {
  readonly width: number;
  readonly tool?: Tool | undefined;
  readonly color?: Color | undefined;
}

export function strokeId(): number {
  const [high = 0, low = 0] = crypto.getRandomValues(new Uint32Array(2));
  return (high & 0x1fffff) * 0x100000000 + low;
}

export function pack(id: number, nib: Nib, points: readonly Point[], subunits = 1): Stroke {
  const packed: number[] = [];
  let x = 0;
  let y = 0;
  for (const point of points) {
    const nextX = Math.round(point.x * subunits);
    const nextY = Math.round(point.y * subunits);
    const pressure = Math.round(Math.min(1, Math.max(0, point.p)) * MOST_PRESSURE);
    if (packed.length && x === nextX && y === nextY) {
      packed[packed.length - 1] = Math.max(packed[packed.length - 1]!, pressure);
      continue;
    }
    packed.push(nextX - x, nextY - y, pressure);
    [x, y] = [nextX, nextY];
  }
  return {
    id,
    width: nib.width,
    points: packed,
    ...(subunits !== 1 && { subunits }),
    ...(nib.tool ? { tool: nib.tool } : {}),
    ...(nib.color ? { color: nib.color } : {}),
  };
}

function radius(pressure: number, width: number): number {
  return width * (pressure ? 0.225 + 0.55 * pressure : 0.5);
}

function distanceSquared(point: Point, from: Point, to: Point, width: number): number {
  const dx = to.x - from.x;
  const dy = to.y - from.y;
  const x = point.x - from.x;
  const y = point.y - from.y;
  const length = dx * dx + dy * dy;
  const along = length ? Math.min(1, Math.max(0, (x * dx + y * dy) / length)) : 0;
  const offX = x - along * dx;
  const offY = y - along * dy;
  const center = offX * offX + offY * offY;
  if (!width) return center;
  const start = radius(from.p, width);
  const change = radius(point.p, width) - (start + along * (radius(to.p, width) - start));
  return center + change * change;
}

export function thinned(points: readonly Point[], tolerance: number, width: number): Point[] {
  if (points.length < 3) return [...points];
  const keep = new Uint8Array(points.length);
  keep[0] = 1;
  keep[points.length - 1] = 1;
  const spans = [0, points.length - 1];
  while (spans.length) {
    const to = spans.pop()!;
    const from = spans.pop()!;
    const [first, last] = [points[from], points[to]];
    if (!first || !last) continue;
    let far = -1;
    let most = tolerance * tolerance;
    for (let at = from + 1; at < to; at++) {
      const point = points[at];
      const off = point ? distanceSquared(point, first, last, width) : 0;
      if (off > most) [far, most] = [at, off];
    }
    if (far > 0) {
      keep[far] = 1;
      spans.push(from, far, far, to);
    }
  }
  return points.filter((_, at) => keep[at]);
}

/** So far may a short line lie off the curve that it stands for. */
const FLAT = 0.25;

/** The point that the curve from one sample to the next is heading for. Where a line turns back it has a corner. */
function heading(before: Point | undefined, from: Point, to: Point): readonly [number, number] {
  const [outX, outY] = [to.x - from.x, to.y - from.y];
  const [inX, inY] = before ? [from.x - before.x, from.y - before.y] : [0, 0];
  if (inX * outX + inY * outY <= 0) return [from.x + outX / 3, from.y + outY / 3];
  // The root of a distance keeps the curve from swinging out where samples far apart follow close ones.
  const came = Math.sqrt(Math.hypot(inX, inY));
  const goes = Math.sqrt(Math.hypot(outX, outY));
  const way = (into: number, out: number) =>
    (goes * (into / came - (into + out) / (came + goes) + out / goes)) / 3;
  return [from.x + way(inX, outX), from.y + way(inY, outY)];
}

/** Goes along the curve from one sample to the next, in lines so short that they look round. */
function bend(
  line: Point[],
  before: Point | undefined,
  from: Point,
  to: Point,
  after: Point | undefined,
): void {
  if (Math.abs(to.x - from.x) + Math.abs(to.y - from.y) < 2) return;
  const [ax, ay] = heading(before, from, to);
  const [bx, by] = heading(after, to, from);
  const off = Math.max(
    Math.hypot(from.x - 2 * ax + bx, from.y - 2 * ay + by),
    Math.hypot(ax - 2 * bx + to.x, ay - 2 * by + to.y),
  );
  const steps = Math.ceil(Math.sqrt((0.75 * off) / FLAT));
  for (let step = 1; step < steps; step++) {
    const t = step / steps;
    const u = 1 - t;
    const [start, a, b, end] = [u * u * u, 3 * u * u * t, 3 * u * t * t, t * t * t];
    line.push({
      x: start * from.x + a * ax + b * bx + end * to.x,
      y: start * from.y + a * ay + b * by + end * to.y,
      p: u * from.p + t * to.p,
    });
  }
}

/** The line that a hand drew. The samples of a quick one lie far apart on it. */
function curve(points: readonly Point[], from: number, until: number): Point[] {
  const line: Point[] = [];
  for (let at = from; at < until; at++) {
    const point = points[at]!;
    if (at > from) bend(line, points[at - 2], points[at - 1]!, point, points[at + 1]);
    line.push(point);
  }
  return line;
}

const round = (value: number) => Math.round(value * 100) / 100;

function outline(points: readonly Point[], width: number): string {
  let path = "";
  let previousRadius = 0;
  for (let at = 0; at < points.length; at++) {
    const { x, y, p } = points[at]!;
    const r = round(radius(p, width));
    path += `M${round(x - r)} ${round(y)}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0Z`;
    const start = points[at - 1];
    if (start && (x !== start.x || y !== start.y)) {
      const dx = x - start.x;
      const dy = y - start.y;
      const length = Math.hypot(dx, dy);
      const nx = -dy / length;
      const ny = dx / length;
      path += `M${round(start.x + nx * previousRadius)} ${round(start.y + ny * previousRadius)}`;
      path += `L${round(x + nx * r)} ${round(y + ny * r)}L${round(x - nx * r)} ${round(y - ny * r)}`;
      path += `L${round(start.x - nx * previousRadius)} ${round(start.y - ny * previousRadius)}Z`;
    }
    previousRadius = r;
  }
  return path;
}

export function paintPath(
  path: SVGPathElement,
  points: readonly Point[],
  width: number,
  from = 0,
  until = points.length,
): void {
  const line = curve(points, from, until);
  if (!path.hasAttribute("stroke-width")) {
    path.setAttribute("d", outline(line, width));
    return;
  }
  const d = line.map(({ x, y }, at) => `${at ? "L" : "M"}${round(x)} ${round(y)}`).join("");
  path.setAttribute("d", line.length === 1 ? `${d}h0` : d);
}

export function touches(points: readonly Point[], x: number, y: number, reach: number): boolean {
  const at = { x, y, p: 0 };
  const squared = reach * reach;
  for (let index = 0; index < points.length; index++) {
    const point = points[index]!;
    if (distanceSquared(at, points[index - 1] ?? point, point, 0) <= squared) return true;
  }
  return false;
}

export function sameSketch(a: Ink["sketch"], b: Ink["sketch"]): boolean {
  if (a === b) return true;
  if (!a || !b || a.length !== b.length) return false;
  return a.every((path, at) => {
    const other = b[at];
    return path.d === other?.d && path.rgb === other.rgb && path.tenths === other.tenths;
  });
}

export function sameInk(mine: Ink, theirs: Ink): boolean {
  return (
    mine === theirs ||
    (mine.height === theirs.height &&
      mine.paper === theirs.paper &&
      sameSketch(mine.sketch, theirs.sketch) &&
      mine.strokes.length === theirs.strokes.length &&
      mine.strokes.every((stroke, at) => {
        const other = theirs.strokes[at];
        return stroke.id === other?.id && stroke.row === other.row;
      }))
  );
}

export function sameInks(
  one: Readonly<Record<string, Ink>>,
  other: Readonly<Record<string, Ink>>,
): boolean {
  if (one === other) return true;
  const ids = Object.keys(one);
  if (ids.length !== Object.keys(other).length) return false;
  return ids.every((id) => {
    const [mine, theirs] = [one[id], other[id]];
    return mine !== undefined && theirs !== undefined && sameInk(mine, theirs);
  });
}

const SVG = "http://www.w3.org/2000/svg";

function illustration(paths: readonly SketchPath[], height: number): SVGSVGElement {
  const drawing = document.createElementNS(SVG, "svg");
  drawing.classList.add("sketch");
  drawing.setAttribute("aria-hidden", "true");
  drawing.setAttribute("viewBox", `0 0 ${WIDE} ${height}`);
  drawing.setAttribute("fill", "none");
  drawing.setAttribute("stroke-linecap", "round");
  drawing.setAttribute("stroke-linejoin", "round");
  for (const { d, rgb, tenths } of paths) {
    const path = document.createElementNS(SVG, "path");
    path.setAttribute("d", d);
    path.setAttribute(tenths ? "stroke" : "fill", `#${rgb.toString(16).padStart(6, "0")}`);
    if (tenths) path.setAttribute("stroke-width", String(tenths / 10));
    drawing.append(path);
  }
  return drawing;
}

const drawnAt = new WeakMap<SVGPathElement, number>();

export function preview(stroke: Stroke): SVGPathElement {
  const path = document.createElementNS(SVG, "path");
  const points = unpack(stroke);
  if (stroke.tool === "marker" && points.every((point) => !point.p))
    path.setAttribute("stroke-width", String(stroke.width));
  paintPath(path, points, stroke.width);
  if (stroke.color) path.dataset.color = stroke.color;
  return path;
}

function strokePath(stroke: Stroke): SVGPathElement {
  const path = preview(stroke);
  path.dataset.stroke = String(stroke.id);
  drawnAt.set(path, stroke.points[1] ?? 0);
  return path;
}

export function sheet(ink: Ink): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.classList.add("ink-sheet");
  svg.setAttribute("aria-hidden", "true");
  const marks = document.createElementNS(SVG, "g");
  marks.classList.add("marks");
  const pens = document.createElementNS(SVG, "g");
  pens.classList.add("pens");
  svg.append(marks, pens);
  resize(svg, ink);
  return svg;
}

export function inkSheet(element: HTMLElement): SVGSVGElement | null {
  return element.querySelector<SVGSVGElement>(":scope > .ink-sheet");
}

export function resize(svg: SVGSVGElement, ink: Ink): void {
  const box = `0 0 ${WIDE} ${ink.height}`;
  if (svg.getAttribute("viewBox") !== box) svg.setAttribute("viewBox", box);
}

const shown = new WeakMap<SVGSVGElement, Ink>();

export function redraw(svg: SVGSVGElement, ink: Ink): void {
  resize(svg, ink);
  const previousInk = shown.get(svg);
  if (previousInk === ink) return;
  if (!sameSketch(previousInk?.sketch, ink.sketch)) {
    if (svg.previousElementSibling?.classList.contains("sketch"))
      svg.previousElementSibling.remove();
    if (ink.sketch) svg.before(illustration(ink.sketch, ink.height));
  }
  shown.set(svg, ink);
  if (previousInk?.strokes === ink.strokes) return;
  const added = ink.strokes.at(-1);
  if (
    previousInk &&
    added &&
    previousInk.strokes.length + 1 === ink.strokes.length &&
    previousInk.strokes.every((stroke, i) => stroke === ink.strokes[i])
  ) {
    layer(svg, added.tool).append(strokePath(added));
    return;
  }
  const wanted = new Set(ink.strokes.map((stroke) => String(stroke.id)));
  const paths = new Map<string, SVGPathElement>();
  for (const path of svg.querySelectorAll<SVGPathElement>("path[data-stroke]")) {
    const id = path.dataset.stroke ?? "";
    if (wanted.has(id)) paths.set(id, path);
    else path.remove();
  }
  const previous = new Map<SVGGElement, Element>();
  const groups = new Map<Tool | undefined, SVGGElement>();
  for (const stroke of ink.strokes) {
    const group = groups.get(stroke.tool) ?? layer(svg, stroke.tool);
    groups.set(stroke.tool, group);
    let path = paths.get(String(stroke.id));
    paths.delete(String(stroke.id));
    if (path?.parentNode !== group || drawnAt.get(path) !== stroke.points[1]) {
      path?.remove();
      path = strokePath(stroke);
    }
    const before = previous.get(group);
    const next = before ? before.nextSibling : group.firstChild;
    if (path !== next) group.insertBefore(path, next);
    previous.set(group, path);
  }
}

export function layer(svg: SVGSVGElement, tool: Tool | undefined): SVGGElement {
  return svg.querySelector(tool === "marker" ? ":scope > .marks" : ":scope > .pens") as SVGGElement;
}

/** How far ink can run. The page has margins around its words. A picture has an end, a drawing grows. */
export function reachOf(id: string | undefined, height: number): Box {
  const page = id === PAGE;
  const bleed = page ? BLEED : 0;
  return {
    left: -bleed,
    top: page ? -ABOVE : 0,
    right: WIDE + bleed,
    bottom: id?.startsWith("file:") ? height : Infinity,
  };
}

/** Where a drawing lies on the screen, and how far a line on it can go. */
export function scaleOf(svg: SVGSVGElement) {
  const box = svg.getBoundingClientRect();
  const reach = reachOf(svg.parentElement?.dataset.ink, svg.viewBox.baseVal.height);
  return { box, scale: box.width ? WIDE / box.width : 0, reach };
}

export function inDrawing(
  { box, scale, reach }: ReturnType<typeof scaleOf>,
  x: number,
  y: number,
  p: number,
): Point {
  return {
    x: Math.min(reach.right, Math.max(reach.left, (x - box.left) * scale)),
    y: Math.min(reach.bottom, Math.max(reach.top, (y - box.top) * scale)),
    p,
  };
}

/** Whether a pen comes down on the paper. In a wide window the paper ends before the window does. */
export function onPaper(svg: SVGSVGElement, { clientX }: PointerEvent): boolean {
  const { box, scale, reach } = scaleOf(svg);
  const x = (clientX - box.left) * scale;
  return x >= reach.left && x <= reach.right;
}
