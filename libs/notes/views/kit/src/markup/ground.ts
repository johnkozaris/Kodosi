import { MOST_SHEET_BYTES, type Place, type Stroke } from "@notes/contract";
import { make } from "../dom";
import { WIDE } from "../ink/ink";
import { meets, strokeBox } from "../ink/shapes";
import type { Picture, Pictures } from "./shared";

/** A picture this many times as tall as it is wide keeps its width and scrolls. */
const LONG = 2;
/** The strokes have the other half of the sheet. */
const MOST = MOST_SHEET_BYTES / 2;
/** What scrolls can take this part of the room that is left, so there is always some for the next view. */
const SHARE = 1 / 8;
/** Two views have some lines in common, so that no seam shows between them. */
const SEAM = 2;
const MOST_PIXELS = 8 * 1024 * 1024;
const [GOOD, PLAIN] = [0.8, 0.5];
/** Nobody can read a view that is smaller than this part of itself. */
const SMALLEST = 0.25;

interface Still extends Omit<Picture, "data"> {
  readonly image: HTMLImageElement;
  readonly letters: number;
}

function source({ mime, data }: Picture): string {
  return `data:${mime};base64,${data}`;
}

/** The pictures under the marks: the views of a page, each at its line, or one picture alone. */
export class Ground implements Pictures {
  readonly root = make("div", "ground");
  place: Place | undefined;
  private stills: Still[] = [];
  private readonly shown: () => void;

  /** `shown` runs once the first picture of a place is there to see. */
  constructor(shown: () => void) {
    this.shown = shown;
  }

  get count(): number {
    return this.stills.length;
  }

  /** The line that the person saw at the top. */
  get first(): number {
    return this.stills[0]?.top ?? 0;
  }

  get scrolls(): boolean {
    const { height, whole } = this.view;
    return whole > height;
  }

  /** How high one view is and all of it, in units of the ink. */
  get view(): { readonly height: number; readonly whole: number } {
    const { width, height, whole } = this.place ?? { width: 1, height: 1, whole: 1 };
    const unit = WIDE / width;
    return { height: Math.min(height, LONG * width) * unit, whole: whole * unit };
  }

  /** It keeps the size that it has now, also in less room. */
  hold(on: boolean): void {
    const { root } = this;
    root.style.setProperty("--held", on ? `${root.clientWidth}px` : "");
  }

  begin(place: Place): void {
    for (const { image } of this.stills) image.remove();
    [this.place, this.stills] = [place, []];
    const { root, scrolls } = this;
    for (const side of ["width", "height", "whole"] as const)
      root.style.setProperty(`--${side}`, String(place[side]));
    root.toggleAttribute("data-scrolls", scrolls);
    root.hidden = true;
  }

  /** Makes a picture as light as the room that is left: with less quality first, and smaller then. There is none when
   * no room is left for one that people can read. */
  async fit(picture: Picture): Promise<Picture | undefined> {
    const left = this.stills.reduce((room, { letters }) => room - letters, MOST);
    const most = this.scrolls ? left * SHARE : left;
    if (picture.data.length <= most) return picture;
    const image = new Image();
    image.src = source(picture);
    await image.decode();
    const { naturalWidth: width, naturalHeight: height } = image;
    const canvas = document.createElement("canvas");
    const context = canvas.getContext("2d")!;
    // This kind of picture has no glass in it.
    const { backgroundColor } = getComputedStyle(this.root);
    let scale = Math.min(1, Math.sqrt(MOST_PIXELS / (width * height)));
    for (let quality = GOOD; ; ) {
      [canvas.width, canvas.height] = [Math.ceil(width * scale), Math.ceil(height * scale)];
      context.fillStyle = backgroundColor;
      context.fillRect(0, 0, canvas.width, canvas.height);
      context.drawImage(image, 0, 0, canvas.width, canvas.height);
      const data = canvas.toDataURL("image/jpeg", quality).split(",")[1] ?? "";
      if (data.length <= most) return { ...picture, mime: "image/jpeg", data };
      if (quality > PLAIN) quality = PLAIN;
      else if (scale < SMALLEST) return;
      else scale *= 0.7;
    }
  }

  /** The person's first view stays on top of the others. */
  lay(picture: Picture): void {
    const { mime, data, top, over } = picture;
    const image = new Image();
    image.className = "still";
    image.alt = "";
    image.src = source(picture);
    image.style.setProperty("--line", String(top));
    this.stills.push({ image, mime, top, over, letters: data.length });
    this.root.prepend(image);
    if (this.count > 1) return;
    const show = () => {
      if (this.stills[0]?.image !== image) return;
      this.root.hidden = false;
      this.shown();
    };
    image.decode().then(show, show);
  }

  at(index: number): Picture {
    const { image, mime, top, over } = this.stills[index]!;
    return { mime, data: image.src.slice(image.src.indexOf(",") + 1), top, over };
  }

  /** The first line in this range that no picture shows without what hangs over the page. */
  gap(from: number, to: number): number | undefined {
    const { height = 0 } = this.place ?? {};
    const views = this.stills.filter(({ over }) => !over.length).map(({ top }) => top);
    let line = from;
    for (const top of views.sort((a, b) => a - b)) {
      if (top > line + 1) break;
      line = Math.max(line, top + height);
    }
    return line < to - 1 ? Math.max(0, line - SEAM) : undefined;
  }

  /**
   * What hung over the page in the first view, such as a bar, stays behind in the middle of it once the page moves.
   * So that view gives way to one without it, unless somebody marked it.
   */
  moved(line: number, strokes: readonly Stroke[]): void {
    const { place } = this;
    const [first] = this.stills;
    if (!place || !first?.over.length) return;
    if (!first.image.hidden && Math.abs(line - first.top) < 1) return;
    if (this.gap(first.top, first.top + place.height) !== undefined) return;
    const unit = WIDE / place.width;
    const hangs = first.over.map(([left, top, width, height]) => ({
      left: left * unit,
      top: (first.top + top) * unit,
      right: (left + width) * unit,
      bottom: (first.top + top + height) * unit,
    }));
    first.image.hidden = !strokes.some((stroke) => {
      const box = strokeBox(stroke);
      return box && hangs.some((bar) => meets(box, bar, 0));
    });
  }
}
