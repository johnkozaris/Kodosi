import type { Stroke } from "@notes/contract";
import { inkSheet, layer, preview, WIDE } from "./ink";
import type { Pad } from "./pad";
import { type Box, boundsOf, meets, strokeBox } from "./shapes";

const AIR = 24;
const MOST_SCALE = 3;
const BUSY_FOR = 12;

/** How large a picture can be. */
export interface Size {
  readonly pixels: number;
  readonly side: number;
}

const SAVED: Size = { pixels: 4 * 1024 * 1024, side: 8192 };
/** An agent makes a larger picture smaller before it looks at it. */
export const READ: Size = { pixels: 1568 * 1568, side: 2576 };
/** So many pictures reach an agent at once. */
const MOST_VIEWS = 4;

type Span = Pick<Box, "top" | "bottom">;

type Look = Pick<CSSStyleDeclaration, "fill" | "stroke">;

/** The colors that the styles give a path in this place. */
function lookIn(group: SVGGElement, path: SVGPathElement): Look {
  group.append(path);
  const { fill, stroke } = getComputedStyle(path);
  path.remove();
  return { fill, stroke };
}

/** Leaves some paper around what is painted. */
export function aired({ left, top, right, bottom }: Box): Box {
  return { left: left - AIR, top: top - AIR, right: right + AIR, bottom: bottom + AIR };
}

/** The views of this height that show all of these things, in as few pictures as hold them. A page in one picture
 * would be a strip that no agent can read. */
export function views(things: readonly Span[], height: number, page: Span): Span[] {
  const inOrder = things.toSorted((a, b) => a.top - b.top);
  for (let most = height; ; most *= 1.5) {
    const found: { top: number; bottom: number }[] = [];
    for (const { top, bottom } of inOrder) {
      const last = found.at(-1);
      if (last && bottom <= last.bottom) continue;
      if (last && bottom - last.top <= most) last.bottom = bottom;
      else found.push({ top, bottom });
    }
    if (found.length > MOST_VIEWS) continue;
    return found.map(({ top, bottom }) => {
      const tall = Math.min(page.bottom - page.top, Math.max(height, bottom - top));
      const from = Math.min(page.bottom - tall, Math.max(page.top, (top + bottom - tall) / 2));
      return { top: from, bottom: from + tall };
    });
  }
}

/** Where something on the screen lies on a pad, in the units of its ink. */
export function placeOn({ layer }: Pad, rect: DOMRect): Box {
  // The person can scroll on while a picture is painted.
  const page = layer.getBoundingClientRect();
  const unit = page.width / WIDE;
  return {
    left: (rect.left - page.left) / unit,
    top: (rect.top - page.top) / unit,
    right: (rect.right - page.left) / unit,
    bottom: (rect.bottom - page.top) / unit,
  };
}

/** Paints a part of a pad on a canvas, in the units of its ink. */
export class Painter {
  protected readonly context: CanvasRenderingContext2D;
  private readonly canvas = document.createElement("canvas");
  private readonly pad: Pad;
  private readonly area: Box;
  private since = performance.now();

  constructor(pad: Pad, paper: HTMLElement, area: Box, { pixels, side }: Size) {
    this.pad = pad;
    this.area = area;
    const [width, height] = [area.right - area.left, area.bottom - area.top];
    const scale = Math.min(
      MOST_SCALE,
      side / Math.max(width, height),
      Math.sqrt(pixels / (width * height)),
    );
    this.canvas.width = Math.max(1, Math.floor(width * scale));
    this.canvas.height = Math.max(1, Math.floor(height * scale));
    this.context = this.canvas.getContext("2d")!;
    this.context.fillStyle = getComputedStyle(paper).backgroundColor;
    this.context.fillRect(0, 0, this.canvas.width, this.canvas.height);
    this.context.scale(scale, scale);
    this.context.translate(-area.left, -area.top);
    this.context.lineCap = this.context.lineJoin = "round";
  }

  /** The picture in base64: a PNG, or a JPEG where that has more than so many letters. */
  finish(letters: number): string {
    // The web view of Android begins with `toBlob` only when it has nothing else to do, seconds later.
    const written = (type: string) => this.canvas.toDataURL(type, 0.8).split(",")[1] ?? "";
    const png = written("image/png");
    const made = png.length <= letters ? png : written("image/jpeg");
    this.canvas.width = 0;
    return made;
  }

  /** Gives the screen a turn while a long page is painted. */
  protected async rest(): Promise<void> {
    if (performance.now() - this.since < BUSY_FOR) return;
    await new Promise((resolve) => setTimeout(resolve));
    this.since = performance.now();
  }

  /** The pixels of the screen in one unit. */
  protected get unit(): number {
    return this.pad.layer.clientWidth / WIDE;
  }

  protected boxOf(rect: DOMRect): Box {
    return placeOn(this.pad, rect);
  }

  /** Where an element lies, unless that is outside of the picture. */
  protected seen(element: Element): Box | undefined {
    const box = this.boxOf(element.getBoundingClientRect());
    return box.bottom >= this.area.top && box.top <= this.area.bottom ? box : undefined;
  }

  /** What an element lies on: a sketch has light paper in every look. */
  protected ground(element: HTMLElement, { left, top, right, bottom }: Box): void {
    this.context.fillStyle = getComputedStyle(element).backgroundColor;
    this.context.fillRect(left, top, right - left, bottom - top);
  }

  protected photo(image: HTMLImageElement | null): void {
    const box = image?.complete && image.naturalWidth ? this.seen(image) : undefined;
    if (!image || !box) return;
    this.ground(image, box);
    const { left, top, right, bottom } = box;
    this.context.drawImage(image, left, top, right - left, bottom - top);
  }

  protected shape(path: SVGPathElement, { fill, stroke }: Look): void {
    const { context } = this;
    const shape = new Path2D(path.getAttribute("d")!);
    const width = Number(path.getAttribute("stroke-width"));
    [context.lineWidth, context.strokeStyle, context.fillStyle] = [width, stroke, fill];
    if (width) context.stroke(shape);
    else context.fill(shape);
  }

  /** The strokes on the pad itself that reach into the picture. */
  protected inside(strokes: readonly Stroke[]): Stroke[] {
    return strokes.filter((stroke) => {
      const box = strokeBox(stroke);
      return box && meets(box, this.area, stroke.width);
    });
  }

  /** Strokes as they look on this sheet, the marks below the pens. */
  async strokes(strokes: readonly Stroke[], sheet: SVGSVGElement): Promise<void> {
    for (const tool of ["marker", undefined] as const) {
      const some = strokes.filter((stroke) => stroke.tool === tool);
      if (!some.length) continue;
      const group = layer(sheet, tool);
      const seen = Number(getComputedStyle(group).opacity);
      const before = seen < 1 ? this.copy() : undefined;
      const looks = new Map<string, Look>();
      for (const stroke of some) {
        const path = preview(stroke);
        const name = `${stroke.color} ${path.hasAttribute("stroke-width")}`;
        const look = looks.get(name) ?? lookIn(group, path);
        looks.set(name, look);
        this.shape(path, look);
        await this.rest();
      }
      if (before) this.veil(before, 1 - seen);
    }
  }

  private copy(): HTMLCanvasElement {
    const { width, height } = this.canvas;
    const copy = document.createElement("canvas");
    [copy.width, copy.height] = [width, height];
    copy.getContext("2d")!.drawImage(this.canvas, 0, 0);
    return copy;
  }

  /** Lets what was there before show through all marks at once, so that two that cross get no darker. */
  private veil(before: HTMLCanvasElement, alpha: number): void {
    const { context } = this;
    context.save();
    context.resetTransform();
    context.globalAlpha = alpha;
    context.drawImage(before, 0, 0);
    context.restore();
    before.width = 0;
  }
}

/** The largest picture in base64 of at most this size and so many letters. */
export async function picture<P extends Painter>(
  painterOf: (size: Size) => P,
  paint: (painter: P) => Promise<void>,
  { pixels, side }: Size,
  letters = Infinity,
): Promise<string | undefined> {
  for (let most = pixels; most > 1; most /= 2) {
    const painter = painterOf({ pixels: most, side });
    await paint(painter);
    const made = painter.finish(letters);
    // A device that has no room for a picture of this size gives none.
    if (made && made.length <= letters) return made;
  }
  return undefined;
}

/** Strokes alone, to keep as a file. */
export async function inkPicture(
  pad: Pad,
  paper: HTMLElement,
  strokes: readonly Stroke[],
): Promise<string | undefined> {
  const area = boundsOf(strokes);
  const sheet = inkSheet(pad.layer);
  if (!area || !sheet) return undefined;
  return picture(
    (size) => new Painter(pad, paper, aired(area), size),
    (painter) => painter.strokes(strokes, sheet),
    SAVED,
  );
}
