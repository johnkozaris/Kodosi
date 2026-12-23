import { element } from "@documents/client";
import type { Rect } from "./file";
import { boxOf, cover, type Point } from "./layer";
import type { Sheet } from "./pages";

export type Tool = "read" | "note" | "redact";

const LEAST_POINTS = 3;

interface Does {
  sheetOf(page: string): Sheet | undefined;
  /** Someone pressed on this page, with whatever tool. */
  pressed(page: string): void;
  /** There is another tool in the hand now. */
  picked(): void;
  note(page: string, at: Point): void;
  redact(page: string, rect: Rect): void;
}

/** What a press on a page does: it puts a note there, or marks what has to go. */
export class Tools {
  private readonly area: HTMLElement;
  private readonly does: Does;
  private tool: Tool = "read";
  private drag: { pointer: number; sheet: Sheet; from: Point; box: HTMLElement } | undefined;

  constructor(area: HTMLElement, does: Does) {
    this.area = area;
    this.does = does;
    area.addEventListener("pointerdown", (event) => this.down(event));
    area.addEventListener("pointermove", (event) => this.move(event));
    area.addEventListener("pointerup", (event) => this.up(event));
    for (const end of ["pointercancel", "lostpointercapture"] as const) {
      area.addEventListener(end, (event) => {
        if (this.drag?.pointer === event.pointerId) this.stop();
      });
    }
  }

  get picked(): Tool {
    return this.tool;
  }

  pick(tool: Tool): void {
    this.tool = tool;
    this.area.dataset.tool = tool;
    if (tool !== "redact") this.stop();
    this.does.picked();
  }

  private stop(): void {
    this.drag?.box.remove();
    this.drag = undefined;
  }

  private down(event: PointerEvent): void {
    const page = (event.target as Element).closest<HTMLElement>(".pdf-page")?.dataset.page;
    if (!page) return;
    this.does.pressed(page);
    const sheet = this.does.sheetOf(page);
    if (!sheet?.viewport || !event.isPrimary || event.button !== 0 || this.drag) return;
    const at = pointOf(sheet, event);
    if (this.tool === "note") {
      this.does.note(page, sheet.viewport.convertToPdfPoint(...at) as Point);
    } else if (this.tool === "redact") {
      event.preventDefault();
      this.area.setPointerCapture(event.pointerId);
      const box = sheet.element.appendChild(element("div", "pdf-redaction"));
      this.drag = { pointer: event.pointerId, sheet, from: at, box };
    }
  }

  private move(event: PointerEvent): void {
    const { drag } = this;
    if (drag?.pointer !== event.pointerId || !drag.sheet.viewport) return;
    cover(drag.box, drag.sheet.viewport, boxOf(drag.from, pointOf(drag.sheet, event)));
  }

  private up(event: PointerEvent): void {
    const { drag } = this;
    if (drag?.pointer !== event.pointerId) return;
    this.stop();
    const { sheet, from } = drag;
    const { viewport } = sheet;
    if (!viewport) return;
    const rect = boxOf(
      viewport.convertToPdfPoint(...from) as Point,
      viewport.convertToPdfPoint(...pointOf(sheet, event)) as Point,
    );
    const [left, bottom, right, top] = rect;
    const large = right - left > LEAST_POINTS && top - bottom > LEAST_POINTS;
    if (large) this.does.redact(sheet.id, rect);
    this.pick("read");
  }
}

/** Where on the page this is, in pixels at its actual size. */
function pointOf(sheet: Sheet, event: PointerEvent): Point {
  const box = sheet.element.getBoundingClientRect();
  const scale = box.width / (sheet.viewport?.width || box.width);
  return [(event.clientX - box.left) / scale, (event.clientY - box.top) / scale];
}
