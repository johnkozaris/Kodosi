import type { Stroke } from "@notes/contract";
import { inkSheet, WIDE } from "../ink/ink";
import { Painter, picture, READ, views } from "../ink/picture";
import { strokeBox } from "../ink/shapes";
import type { Ground } from "./ground";
import type { MarkPad } from "./pad";

class MarkPainter extends Painter {
  paint(ground: Ground, strokes: readonly Stroke[], sheet: SVGSVGElement): Promise<void> {
    const images = ground.root.querySelectorAll<HTMLImageElement>(":scope > .still:not([hidden])");
    for (const image of images) this.photo(image);
    return this.strokes(this.inside(strokes), sheet);
  }
}

/** What an agent gets to see, as PNGs in base64. Without a stroke that is the view at `line`, the one at the top of
 * the screen, in units of the ink. */
export async function picturesOf(
  ground: Ground,
  pad: MarkPad,
  strokes: readonly Stroke[],
  line: number,
): Promise<string[]> {
  const sheet = inkSheet(pad.layer)!;
  const { height, whole } = ground.view;
  const boxes = strokes.flatMap((stroke) => strokeBox(stroke) ?? []);
  const marks = boxes.length ? boxes : [{ top: line, bottom: line + height }];
  const pictures: string[] = [];
  for (const view of views(marks, height, { top: 0, bottom: whole })) {
    const png = await picture(
      (size) => new MarkPainter(pad, ground.root, { left: 0, right: WIDE, ...view }, size),
      (painter) => painter.paint(ground, strokes, sheet),
      READ,
    );
    if (png) pictures.push(png);
  }
  return pictures;
}
