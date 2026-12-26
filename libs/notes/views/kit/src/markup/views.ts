import type { Stroke } from "@notes/contract";
import { inkSheet, WIDE } from "../ink/ink";
import { MOST_PIXELS_READ, Painter, picture } from "../ink/picture";
import { type Box, strokeBox } from "../ink/shapes";
import type { Ground } from "./ground";
import type { MarkPad } from "./pad";

/** So many pictures reach an agent at once. */
const MOST_VIEWS = 4;

/** The views with the strokes, in as few pictures as hold them. Without a stroke, the view at this line. */
function views(ground: Ground, strokes: readonly Stroke[], line: number): Box[] {
  const { height, whole } = ground.view;
  const boxes = strokes.flatMap((stroke) => strokeBox(stroke) ?? []);
  const marks = boxes.length ? boxes : [{ top: line, bottom: line + height }];
  marks.sort((a, b) => a.top - b.top);
  for (let most = height; ; most *= 1.5) {
    const found: { top: number; bottom: number }[] = [];
    for (const { top, bottom } of marks) {
      const last = found.at(-1);
      if (last && Math.max(last.bottom, bottom) - last.top <= most)
        last.bottom = Math.max(last.bottom, bottom);
      else found.push({ top, bottom });
    }
    if (found.length > MOST_VIEWS) continue;
    return found.map(({ top, bottom }) => {
      const tall = Math.min(whole, Math.max(height, bottom - top));
      const from = Math.min(whole - tall, Math.max(0, (top + bottom - tall) / 2));
      return { left: 0, top: from, right: WIDE, bottom: from + tall };
    });
  }
}

class MarkPainter extends Painter {
  paint(ground: Ground, strokes: readonly Stroke[], sheet: SVGSVGElement): Promise<void> {
    const images = ground.root.querySelectorAll<HTMLImageElement>(":scope > .still:not([hidden])");
    for (const image of images) this.photo(image);
    return this.strokes(strokes, sheet);
  }
}

/** What an agent gets to see, as PNGs in base64. `line` is the one at the top of the screen, in units of the ink. */
export async function picturesOf(
  ground: Ground,
  pad: MarkPad,
  strokes: readonly Stroke[],
  line: number,
): Promise<string[]> {
  const sheet = inkSheet(pad.layer)!;
  const pictures: string[] = [];
  for (const view of views(ground, strokes, line)) {
    const png = await picture(
      (pixels) => new MarkPainter(pad, ground.root, view, pixels),
      (painter) => painter.paint(ground, strokes, sheet),
      MOST_PIXELS_READ,
    );
    if (png) pictures.push(png);
  }
  return pictures;
}
