import { inkSheet, WIDE } from "../ink/ink";
import { aired, Painter, picture, placeOn, READ, type Size, views } from "../ink/picture";
import { type Box, boundsOf, meets, strokeBox } from "../ink/shapes";
import type { Editor } from "./editor";

/** An agent reads the handwriting on this much of a page at once. */
const READABLE = 2 * WIDE;

/** What the page has on it, from its left edge to its right one, in the units of its ink. */
function written({ lines, elements, writing, pad }: Editor): Box | undefined {
  const ink = boundsOf(writing.ink.strokes);
  const last = elements[lines.findLastIndex(({ kind, text }) => kind !== "text" || text.trim())];
  if (!last || !writing.layer.clientWidth) return ink;
  const { bottom } = placeOn(pad, last.getBoundingClientRect());
  return {
    left: Math.min(0, ink?.left ?? 0),
    top: Math.min(0, ink?.top ?? 0),
    right: Math.max(WIDE, ink?.right ?? 0),
    bottom: Math.max(bottom, ink?.bottom ?? 0),
  };
}

/** Where the page has more than words: its handwriting, its drawings and its pictures. */
function drawn({ root, writing, pad }: Editor): Box[] {
  const shows = ":scope > .ink-sheet, .sketch, img";
  const blocks = [...root.children].filter((block) => block.querySelector(shows));
  return [
    ...writing.ink.strokes.flatMap((stroke) => strokeBox(stroke) ?? []),
    ...blocks.map((block) => placeOn(pad, block.getBoundingClientRect())),
  ];
}

/** Paints what stands on a page of the notebook. */
class PagePainter extends Painter {
  private readonly editor: Editor;

  constructor(editor: Editor, paper: HTMLElement, area: Box, size: Size) {
    super(editor.pad, paper, area, size);
    this.editor = editor;
  }

  /** Everything, with the ink of the page above. */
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
    await this.strokes(this.inside(writing.ink.strokes), inkSheet(writing.layer)!);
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
    const put = (from: number, to: number): void => {
      range.setStart(node, from);
      range.setEnd(node, to);
      const [first, ...more] = range.getClientRects();
      if (!first) return;
      // A word can break at its hyphen, and a whole paragraph of Japanese is one word.
      const half = Math.ceil((from + to) / 2);
      if (more.length && half < to) {
        put(from, half);
        put(half, to);
        return;
      }
      const { left, top, right, bottom } = this.boxOf(first);
      const middle = (top + bottom) / 2;
      const words = node.data.slice(from, to);
      context.fillText(words, left, middle + (above - below) / 2, right - left);
      if (struck) context.fillRect(left, middle, right - left, 1.5);
    };
    for (const { 0: word, index } of node.data.matchAll(/\S+/g)) put(index, index + word.length);
  }

  private sketch(element: HTMLElement): void {
    for (const path of element.querySelectorAll<SVGPathElement>(":scope > .sketch > path"))
      this.shape(path, getComputedStyle(path));
  }
}

/** A page or a part of it as the person sees it, wherever it has more than words, for an agent to read: pictures
 * in base64, from top to bottom, with at most so many letters in all. There are none when one did not work out. */
export async function pagePictures(
  editor: Editor,
  paper: HTMLElement,
  letters: number,
  part = written(editor),
): Promise<string[] | undefined> {
  if (!part) return undefined;
  const { left, right } = part;
  const found = views(
    drawn(editor).filter((box) => meets(box, part, 0)),
    READABLE,
    part,
  );
  const pictures: string[] = [];
  for (const view of found) {
    const made = await picture(
      (size) => new PagePainter(editor, paper, aired({ left, right, ...view }), size),
      (painter) => painter.all(),
      READ,
      letters / found.length,
    );
    if (!made) return undefined;
    pictures.push(made);
  }
  return pictures;
}
