import type { Link, TextLook, Theme } from "./text";

export interface Shape {
  id: string;
  name: string;
  kind: string;
  placeholder: string | null;
  x: number;
  y: number;
  width: number;
  height: number;
  rotation: number;
  geometry: string | null;
  fill: string | null;
  line: string | null;
  asset: string | null;
  link: Link | null;
  text: unknown;
  look: TextLook | null;
  order: number;
  source: string | null;
}

export interface Slide {
  id: string;
  position: number;
  shapes: Shape[];
  behind: Shape[];
  background: string | null;
}

export interface Snapshot {
  width: number;
  height: number;
  slides: Slide[];
  theme: Theme | null;
}

export type Fields = Partial<
  Pick<Shape, "x" | "y" | "width" | "height" | "rotation" | "fill" | "line" | "order">
>;

export type Change =
  | { kind: "shape"; slide: string; shape: string; fields: Fields }
  | { kind: "text"; slide: string; shape: string; steps: unknown[] }
  | { kind: "moveSlide"; slide: string; position: number }
  | { kind: "addSlide"; slide: string; position: number }
  | { kind: "removeSlide"; slide: string }
  | { kind: "addShape"; slide: string; shape: Shape }
  | { kind: "removeShape"; slide: string; shape: string };

export const EMU_PER_PIXEL = 9525;
export const TURN_UNITS = 60000;

export function pixels(emu: number): number {
  return emu / EMU_PER_PIXEL;
}

const LEAST_ID = 256;
const ID_ROOM = 2 ** 30;

export function newId(taken: readonly { id: string }[]): string {
  for (;;) {
    const id = String(LEAST_ID + Math.floor(Math.random() * (ID_ROOM - LEAST_ID)));
    if (!taken.some((known) => known.id === id)) return id;
  }
}

/** The pictures on these slides. */
export function assetsOf(slides: readonly Slide[]): Set<string> {
  const shapes = slides.flatMap((slide) => [...slide.behind, ...slide.shapes]);
  return new Set(shapes.flatMap(({ asset }) => asset ?? []));
}

/** The slides as this page knows them, with every change since the file was opened. */
export class Deck {
  readonly width: number;
  readonly height: number;
  readonly theme: Theme | null;
  slides: Slide[];

  constructor({ width, height, theme, slides }: Snapshot) {
    this.width = width;
    this.height = height;
    this.theme = theme;
    this.slides = slides;
  }

  slide(id: string): Slide | undefined {
    return this.slides.find((slide) => slide.id === id);
  }

  shape(slide: string, id: string): Shape | undefined {
    return this.slide(slide)?.shapes.find((shape) => shape.id === id);
  }

  /** The position that puts a slide at this place among the others. */
  positionAt(index: number): number {
    const before = this.slides[index - 1]?.position;
    const after = this.slides[index]?.position;
    if (before === undefined) return (after ?? 1) - 1;
    return after === undefined ? before + 1 : (before + after) / 2;
  }

  /** Puts a change in. A change of what is gone changes nothing. */
  change(change: Change): void {
    const slide = this.slide(change.slide);
    switch (change.kind) {
      case "addSlide": {
        const { slide: id, position } = change;
        if (!slide) this.slides.push({ id, position, shapes: [], behind: [], background: null });
        break;
      }
      case "removeSlide":
        this.slides = this.slides.filter((known) => known !== slide);
        break;
      case "moveSlide":
        if (slide) slide.position = change.position;
        break;
      case "addShape":
        if (!this.shape(change.slide, change.shape.id)) slide?.shapes.push(change.shape);
        break;
      case "removeShape":
        if (slide) slide.shapes = slide.shapes.filter(({ id }) => id !== change.shape);
        break;
      case "shape":
        Object.assign(this.shape(change.slide, change.shape) ?? {}, change.fields);
        break;
    }
    this.slides.sort((left, right) => left.position - right.position);
  }
}

/** Drops the changes that no longer fit a newly opened file, and remembers whether one is lost. */
export class Fitting {
  private readonly held: Map<string, Set<string>>;
  lost = false;

  constructor(slides: readonly Slide[]) {
    this.held = new Map(
      slides.map((slide) => [slide.id, new Set(slide.shapes.map(({ id }) => id))]),
    );
  }

  fit(change: Change): Change | null {
    const shapes = this.held.get(change.slide);
    switch (change.kind) {
      case "addSlide":
        if (shapes) return null;
        this.held.set(change.slide, new Set());
        return change;
      case "removeSlide":
        return this.held.delete(change.slide) ? change : null;
      case "addShape":
        if (!shapes) return this.gone();
        if (shapes.has(change.shape.id)) return null;
        shapes.add(change.shape.id);
        return change;
      case "removeShape":
        return shapes?.delete(change.shape) ? change : null;
      case "moveSlide":
        return shapes ? change : this.gone();
      case "shape":
      case "text":
        return shapes?.has(change.shape) ? change : this.gone();
    }
  }

  private gone(): null {
    this.lost = true;
    return null;
  }
}

/** Whether a change is about this slide, or about this shape of it. */
export function touches(change: Change, slide: string, shape?: string): boolean {
  if (change.slide !== slide) return false;
  if (shape === undefined) return true;
  if (change.kind === "addShape") return change.shape.id === shape;
  return "shape" in change && change.shape === shape;
}
