import type { Stroke } from "@notes/contract";
import type { Editor } from "../page/editor";
import { inkSheet, layer, preview, WIDE } from "./ink";
import { type Box, boundsOf } from "./shapes";

const AIR = 24;
const MOST_SCALE = 3;
const MOST_SIDE = 8192;
const MOST_PIXELS_SAVED = 4 * 1024 * 1024;
/** An agent makes a larger picture smaller before it looks at it. */
const MOST_PIXELS_READ = 1568 * 1568;
const BUSY_FOR = 12;

/** What the page has on it, from its left edge to its right one, in the units of its ink. */
function written({ lines, elements, writing }: Editor): Box | undefined {
  const { top, width } = writing.layer.getBoundingClientRect();
  const ink = boundsOf(writing.ink.strokes);
  const last = elements[lines.findLastIndex(({ kind, text }) => kind !== "text" || text.trim())];
  if (!last || !width) return ink;
  const bottom = ((last.getBoundingClientRect().bottom - top) * WIDE) / width;
  return {
    left: Math.min(0, ink?.left ?? 0),
    top: Math.min(0, ink?.top ?? 0),
    right: Math.max(WIDE, ink?.right ?? 0),
    bottom: Math.max(bottom, ink?.bottom ?? 0),
  };
}

type Look = Pick<CSSStyleDeclaration, "fill" | "stroke">;

/** The colors that the styles of the page give a path in this place. */
function lookIn(group: SVGGElement, path: SVGPathElement): Look {
  group.append(path);
  const { fill, stroke } = getComputedStyle(path);
  path.remove();
  return { fill, stroke };
}

/** Paints a part of the page on a canvas, in the units of its ink. */
class Painter {
  private readonly canvas = document.createElement("canvas");
  private readonly context: CanvasRenderingContext2D;
  private readonly editor: Editor;
  private readonly area: Box;
  private since = performance.now();

  constructor(editor: Editor, paper: HTMLElement, around: Box, pixels: number) {
    this.editor = editor;
    const area = {
      left: around.left - AIR,
      top: around.top - AIR,
      right: around.right + AIR,
      bottom: around.bottom + AIR,
    };
    this.area = area;
    const [width, height] = [area.right - area.left, area.bottom - area.top];
    const scale = Math.min(
      MOST_SCALE,
      MOST_SIDE / Math.max(width, height),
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

  /** The picture as a PNG in base64. */
  finish(): string {
    // The web view of Android begins with `toBlob` only when it has nothing else to do, seconds later.
    const png = this.canvas.toDataURL("image/png").split(",")[1] ?? "";
    this.canvas.width = 0;
    return png;
  }

  /** Gives the screen a turn while a long page is painted. */
  private async rest(): Promise<void> {
    if (performance.now() - this.since < BUSY_FOR) return;
    await new Promise((resolve) => setTimeout(resolve));
    this.since = performance.now();
  }

  /** The pixels of the screen in one unit. */
  private get unit(): number {
    return this.editor.writing.layer.clientWidth / WIDE;
  }

  private boxOf(rect: DOMRect): Box {
    // The person can scroll on while this paints.
    const page = this.editor.writing.layer.getBoundingClientRect();
    const unit = page.width / WIDE;
    return {
      left: (rect.left - page.left) / unit,
      top: (rect.top - page.top) / unit,
      right: (rect.right - page.left) / unit,
      bottom: (rect.bottom - page.top) / unit,
    };
  }

  /** Where an element lies, unless that is outside of the picture. */
  private seen(element: Element): Box | undefined {
    const box = this.boxOf(element.getBoundingClientRect());
    return box.bottom >= this.area.top && box.top <= this.area.bottom ? box : undefined;
  }

  /** Everything that stands on the page, with its ink above. */
  async all(): Promise<void> {
    const { root, inks, writing } = this.editor;
    for (const element of root.children) {
      const box = this.seen(element);
      if (!(element instanceof HTMLElement) || !box) continue;
      this.ground(element, box);
      this.photo(element.querySelector("img"));
      this.lines(element);
      await this.words(element);
      const ink = inks[element.dataset.ink ?? ""];
      const sheet = inkSheet(element);
      if (!ink || !sheet) continue;
      this.context.save();
      this.context.translate(box.left, box.top);
      this.context.scale((box.right - box.left) / WIDE, (box.right - box.left) / WIDE);
      this.sketch(element);
      await this.strokes(ink.strokes, sheet);
      this.context.restore();
    }
    this.boxes();
    await this.strokes(writing.ink.strokes, inkSheet(writing.layer)!);
  }

  /** What an element lies on: a sketch has light paper in every look. */
  private ground(element: HTMLElement, { left, top, right, bottom }: Box): void {
    this.context.fillStyle = getComputedStyle(element).backgroundColor;
    this.context.fillRect(left, top, right - left, bottom - top);
  }

  private photo(image: HTMLImageElement | null): void {
    const box = image?.complete && image.naturalWidth ? this.seen(image) : undefined;
    if (!image || !box) return;
    this.ground(image, box);
    const { left, top, right, bottom } = box;
    this.context.drawImage(image, left, top, right - left, bottom - top);
  }

  /** The lines around the cells of a table, and the one across the page. */
  private lines(element: HTMLElement): void {
    const { context } = this;
    context.lineWidth = 1;
    context.strokeStyle = getComputedStyle(element).color;
    for (const part of element.querySelectorAll("th, td, hr")) {
      const { left, top, right, bottom } = this.boxOf(part.getBoundingClientRect());
      context.strokeRect(left, top, right - left, bottom - top);
    }
  }

  /** The boxes beside tasks. */
  private boxes(): void {
    const { context, editor } = this;
    for (const key of editor.root.parentElement?.querySelectorAll(".box") ?? []) {
      const sign = [...key.children].find((child) => child.getClientRects().length);
      const box = sign && this.seen(sign);
      if (!box) continue;
      const size = box.right - box.left;
      const at = (x: number, y: number) => [box.left + x * size, box.top + y * size] as const;
      context.lineWidth = size / 12;
      context.strokeStyle = getComputedStyle(key).color;
      context.strokeRect(...at(0.2, 0.2), 0.6 * size, 0.6 * size);
      if (key.getAttribute("aria-checked") !== "true") continue;
      context.beginPath();
      context.moveTo(...at(0.33, 0.5));
      context.lineTo(...at(0.46, 0.64));
      context.lineTo(...at(0.68, 0.36));
      context.stroke();
    }
  }

  private async words(element: HTMLElement): Promise<void> {
    for (const line of element.querySelectorAll<HTMLElement>(".ln[data-kind]")) {
      const box = this.seen(line);
      if (box) this.sign(line, box);
      await this.rest();
    }
    const texts = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
    for (let node = texts.nextNode(); node; node = texts.nextNode()) {
      const holder = node.parentElement;
      if (holder && !holder.closest(".table-actions") && this.seen(holder))
        this.write(node as Text, holder);
      await this.rest();
    }
  }

  /** What stands before the words of a line: a bullet, a number or the bar of a quote. */
  private sign({ dataset: { kind, ordinal } }: HTMLElement, box: Box): void {
    const { context } = this;
    const { color, fontFamily, fontSize, lineHeight } = getComputedStyle(this.editor.root);
    const size = Number.parseFloat(fontSize) / this.unit;
    const middle = box.top + Number.parseFloat(lineHeight) / this.unit / 2;
    context.fillStyle = color;
    if (kind === "quote") context.fillRect(box.left, box.top, 4, box.bottom - box.top);
    else if (kind === "ul")
      context.fillRect(box.left + size / 3, middle - size / 6, size / 3, size / 3);
    else if (kind === "ol") {
      context.font = `600 ${size}px ${fontFamily}`;
      context.fillText(`${ordinal}.`, box.left, middle + size / 3);
    }
  }

  /** Writes the words one by one, each where the page has it. */
  private write(node: Text, holder: HTMLElement): void {
    const { context, unit } = this;
    const { color, fontFamily, fontSize, fontStyle, fontWeight } = getComputedStyle(holder);
    const struck = holder.closest('[data-kind="done"], del');
    context.font = `${fontStyle} ${fontWeight} ${Number.parseFloat(fontSize) / unit}px ${fontFamily}`;
    context.fillStyle = color;
    const { fontBoundingBoxAscent: above, fontBoundingBoxDescent: below } =
      context.measureText("x");
    const range = document.createRange();
    for (const { 0: word, index } of node.data.matchAll(/\S+/g)) {
      range.setStart(node, index);
      range.setEnd(node, index + word.length);
      const [first] = range.getClientRects();
      if (!first) continue;
      const { left, top, right, bottom } = this.boxOf(first);
      const middle = (top + bottom) / 2;
      context.fillText(word, left, middle + (above - below) / 2, right - left);
      if (struck) context.fillRect(left, middle, right - left, 1.5);
    }
  }

  private sketch(element: HTMLElement): void {
    for (const path of element.querySelectorAll<SVGPathElement>(":scope > .sketch > path"))
      this.shape(path, getComputedStyle(path));
  }

  private shape(path: SVGPathElement, { fill, stroke }: Look): void {
    const { context } = this;
    const shape = new Path2D(path.getAttribute("d")!);
    const width = Number(path.getAttribute("stroke-width"));
    [context.lineWidth, context.strokeStyle, context.fillStyle] = [width, stroke, fill];
    if (width) context.stroke(shape);
    else context.fill(shape);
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

/** The largest PNG in base64 of at most so many pixels and letters. */
async function picture(
  editor: Editor,
  paper: HTMLElement,
  area: Box | undefined,
  paint: (painter: Painter) => Promise<void>,
  pixels: number,
  letters = Infinity,
): Promise<string | undefined> {
  if (!area) return undefined;
  for (let most = pixels; most > 1; most /= 2) {
    const painter = new Painter(editor, paper, area, most);
    await paint(painter);
    const png = painter.finish();
    if (png.length <= letters) return png;
  }
  return undefined;
}

/** Strokes alone, to keep as a file. */
export function inkPicture(
  editor: Editor,
  paper: HTMLElement,
  strokes: readonly Stroke[],
): Promise<string | undefined> {
  const sheet = inkSheet(editor.writing.layer)!;
  const paint = (painter: Painter) => painter.strokes(strokes, sheet);
  return picture(editor, paper, boundsOf(strokes), paint, MOST_PIXELS_SAVED);
}

/** The page as the person sees it, or a part of it, for an agent to read. */
export function pagePicture(
  editor: Editor,
  paper: HTMLElement,
  letters: number,
  part = written(editor),
): Promise<string | undefined> {
  return picture(editor, paper, part, (painter) => painter.all(), MOST_PIXELS_READ, letters);
}
