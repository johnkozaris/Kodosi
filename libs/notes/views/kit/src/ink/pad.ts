import type { Ink } from "@notes/contract";

/** What the hand does at once. Nothing from elsewhere comes in between until it is over. */
export interface Step {
  /** Puts this in the place of the ink that was there. */
  put(id: string, ink: Ink): void;
  over(): void;
}

/** What a pen writes on: a page of the notebook, or something that a person marks. Each drawing on it has a name. */
export interface Pad {
  /** What shows the ink of the page itself. It lies on the paper, over all that stands there. */
  readonly layer: HTMLElement;
  /** Whether the pen writes here now. */
  readonly takesInk: boolean;
  /** Whether each stroke is writing. Else a scribble erases, and a line whose end is held still gets straight. */
  readonly writesOnly: boolean;
  /** What a pen writes on in this place: a drawing, a picture, or the page. */
  surface(target: Element): HTMLElement | undefined;
  /** What shows the drawing with this name. */
  element(id: string): HTMLElement | undefined;
  /** The ink of a drawing, where it shows. */
  ink(id: string): Ink | undefined;
  /** Keeps strokes of the page drawn, also while nobody sees them. */
  pin(strokes: ReadonlySet<number> | undefined): void;
  begin(): Step;
}
