import { colorOf } from "@documents/client";
import type { Peer } from "@documents/contract";
import type { PageViewport } from "pdfjs-dist/legacy/build/pdf.mjs";
import type { Note, Place, Rect } from "./file";
import type { Annotation, Sheet } from "./pages";

/** What the layer of a page shows, and who hears what someone does with it. */
export interface Desk {
  readonly people: readonly Peer[];
  readonly canEdit: boolean;
  notesOn(page: string): Iterable<readonly [id: string, note: Note]>;
  valueOf(field: string): string | undefined;
  fill(field: string, value: string): void;
  press(id: string, note: Note): void;
  goTo(place: Annotation["dest"]): void;
}

export type Point = [x: number, y: number];

export function boxOf([x, y]: Point, [toX, toY]: Point): Rect {
  return [Math.min(x, toX), Math.min(y, toY), Math.max(x, toX), Math.max(y, toY)];
}

/** Puts an element over a box of the page, given in pixels at its actual size. */
export function cover(element: HTMLElement, viewport: PageViewport, box: Rect): void {
  const [left, top, right, bottom] = box;
  element.style.left = `${(left / viewport.width) * 100}%`;
  element.style.top = `${(top / viewport.height) * 100}%`;
  element.style.width = `${((right - left) / viewport.width) * 100}%`;
  element.style.height = `${((bottom - top) / viewport.height) * 100}%`;
}

function place(element: HTMLElement, viewport: PageViewport, [x, y, toX, toY]: Rect): void {
  const from = viewport.convertToViewportPoint(x, y) as Point;
  cover(element, viewport, boxOf(from, viewport.convertToViewportPoint(toX, toY) as Point));
}

export function drawLayer(sheet: Sheet, desk: Desk): void {
  const { viewport, annotations = [] } = sheet;
  if (!viewport) return;
  sheet.layer.replaceChildren();
  for (const link of annotations) {
    if (link.subtype === "Link") drawLink(sheet, viewport, link, desk);
  }
  drawFields(sheet, desk);
  drawNotes(sheet, desk);
}

function drawLink({ layer }: Sheet, viewport: PageViewport, link: Annotation, desk: Desk): void {
  if (!link.url && !link.dest) return;
  const mark = layer.appendChild(document.createElement("a"));
  mark.className = "pdf-link";
  place(mark, viewport, link.rect);
  if (link.url) {
    mark.href = link.url;
    mark.target = "_blank";
    mark.rel = "noopener";
    mark.title = link.url;
    return;
  }
  mark.href = "#";
  mark.addEventListener("click", (event) => {
    event.preventDefault();
    desk.goTo(link.dest);
  });
}

/** Draws the fields of a page, or those with this name anew. */
export function drawFields(
  { layer, viewport, annotations = [] }: Sheet,
  desk: Desk,
  only?: string,
) {
  if (!viewport) return;
  for (const input of layer.querySelectorAll(".pdf-field")) {
    if (only === undefined || input.ariaLabel === only) input.remove();
  }
  for (const widget of annotations) {
    const name = widget.fieldName;
    if (widget.subtype !== "Widget" || !name || (only !== undefined && name !== only)) continue;
    const value = desk.valueOf(name) ?? String(widget.fieldValue ?? "");
    const input = fieldOf(widget, value, (value) => desk.fill(name, value));
    if (!input) continue;
    input.className = "pdf-field";
    input.disabled = !desk.canEdit;
    input.ariaLabel = name;
    place(input, viewport, widget.rect);
    layer.append(input);
  }
}

function fieldOf(widget: Annotation, value: string, fill: (value: string) => void) {
  if (widget.fieldType === "Ch") {
    const select = document.createElement("select");
    for (const option of widget.options ?? []) {
      select.add(new Option(option.displayValue, option.exportValue));
    }
    select.value = value;
    select.addEventListener("change", () => fill(select.value));
    return select;
  }
  const input = document.createElement("input");
  if (widget.fieldType === "Btn") {
    if (!widget.checkBox && !widget.radioButton) return undefined;
    input.type = widget.radioButton ? "radio" : "checkbox";
    input.checked = value === widget.exportValue;
    input.addEventListener("change", () =>
      fill(input.checked ? (widget.exportValue ?? "Yes") : "Off"),
    );
  } else {
    input.value = value;
    input.addEventListener("change", () => fill(input.value));
  }
  return input;
}

export function drawNotes(sheet: Sheet, desk: Desk): void {
  const { id: page, layer, viewport } = sheet;
  if (!viewport) return;
  for (const mark of layer.querySelectorAll(".pdf-note")) mark.remove();
  for (const [id, note] of desk.notesOn(page)) {
    const mark = layer.appendChild(document.createElement("button"));
    mark.type = "button";
    mark.className = "pdf-note";
    mark.title = note.author ? `${note.author}: ${note.text}` : note.text;
    mark.dataset.note = id;
    if (note.color) mark.style.background = `#${note.color}66`;
    place(mark, viewport, note.rect);
    mark.addEventListener("click", (event) => {
      event.stopPropagation();
      desk.press(id, note);
    });
  }
  drawPeople(sheet, desk);
}

export function drawPeople({ id: page, layer }: Sheet, desk: Desk): void {
  const placeOf = (peer: Peer) => peer.place as Place | null;
  layer.querySelector(".pdf-people")?.remove();
  for (const note of layer.querySelectorAll<HTMLElement>(".pdf-note")) {
    const chosen = desk.people.find((peer) => placeOf(peer)?.note === note.dataset.note);
    note.style.outline = chosen ? `2px solid ${colorOf(chosen.person)}` : "";
  }
  const here = desk.people.filter((peer) => placeOf(peer)?.page === page);
  if (here.length === 0) return;
  const people = layer.appendChild(document.createElement("div"));
  people.className = "pdf-people";
  for (const { name, person } of here) {
    const mark = people.appendChild(document.createElement("span"));
    mark.className = "pdf-peer";
    mark.textContent = name;
    mark.style.background = colorOf(person);
  }
}
