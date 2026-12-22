import { colorOf } from "@documents/client";
import type { Peer } from "@documents/contract";
import { sheetContentViewportKeys, type Viewport } from "@univerjs/preset-sheets-core";
import { createElement, Pencil } from "lucide";
import { type Change, movePlace, movesLines, type Place } from "./change";
import type { Grid } from "./grid";

interface Marked {
  peer: Peer;
  place: Place;
  /** The place is one of this revision. */
  rev: number;
  mark: HTMLElement | undefined;
}

/** The cells that other people chose, framed over the grid. */
export class People {
  readonly element = document.createElement("div");
  private marked = new Map<string, Marked>();
  private grid: Grid | undefined;
  private waiting = 0;

  constructor() {
    this.element.className = "xlsx-marks";
  }

  open(grid: Grid): void {
    this.grid = grid;
    this.marked.clear();
    this.element.replaceChildren();
  }

  /** Shows these people. Their places are those of the host, before the changes that wait here. */
  show(peers: readonly Peer[], rev: number, waiting: readonly Change[]): void {
    const before = this.marked;
    this.marked = new Map();
    for (const peer of peers) {
      const at = peer.place as Place | null;
      if (at?.row === undefined) continue;
      const known = before.get(peer.id);
      if (known?.peer === peer) {
        this.marked.set(peer.id, known);
        continue;
      }
      const same =
        known?.peer.name === peer.name &&
        known.peer.person === peer.person &&
        Boolean(known.place.editing) === Boolean(at.editing);
      const mark = same ? known?.mark : undefined;
      this.marked.set(peer.id, { peer, place: waiting.reduce(movePlace, at), rev, mark });
    }
    for (const [id, { mark }] of before) if (this.marked.get(id)?.mark !== mark) mark?.remove();
    this.update();
  }

  /** Moves the frames with the lines of the sheet. A change of one's own is before every place. */
  move(change: Change, rev: number): void {
    if (movesLines(change)) {
      for (const marked of this.marked.values()) {
        if (marked.rev < rev) marked.place = movePlace(marked.place, change);
      }
    }
    this.update();
  }

  update(): void {
    if (this.marked.size === 0) return;
    this.waiting ||= requestAnimationFrame(() => {
      this.waiting = 0;
      this.draw();
    });
  }

  private draw(): void {
    const render = this.grid?.render;
    const sheet = this.grid?.workbook?.getActiveSheet();
    if (!render || !sheet) return;
    const panes = sheetContentViewportKeys.flatMap((key) => {
      const pane = render.scene.getViewport(key);
      return pane?.isActive ? [pane] : [];
    });
    const cells = render.engine.getCanvasElement().getBoundingClientRect();
    const frame = this.element.getBoundingClientRect();
    const zoom = sheet.getZoom();
    for (const marked of this.marked.values()) {
      const { row, column = 0, endRow = row, endColumn = column, sheet: on } = marked.place;
      let box = null;
      if (on === sheet.getSheetId() && row !== undefined && endRow !== undefined) {
        const { left, top } = sheet.getRange(row, column).getCellRect();
        const { right, bottom } = sheet.getRange(endRow, endColumn).getCellRect();
        box = visibleMark({ left, top, right, bottom }, panes, zoom);
      }
      if (!box) {
        marked.mark?.remove();
        marked.mark = undefined;
        continue;
      }
      marked.mark ??= this.element.appendChild(markOf(marked));
      const { style } = marked.mark;
      style.left = `${box.left + cells.left - frame.left}px`;
      style.top = `${box.top + cells.top - frame.top}px`;
      style.width = `${box.right - box.left}px`;
      style.height = `${box.bottom - box.top}px`;
    }
  }
}

function markOf({ peer, place }: Marked): HTMLElement {
  const color = colorOf(peer.person);
  const mark = document.createElement("div");
  mark.className = "xlsx-mark";
  mark.style.borderColor = color;
  const name = mark.appendChild(document.createElement("span"));
  name.style.background = color;
  if (place.editing) name.append(createElement(Pencil, { class: "xlsx-editing" }));
  name.append(peer.name);
  return mark;
}

type Pane = Pick<
  Viewport,
  "left" | "top" | "width" | "height" | "viewportScrollX" | "viewportScrollY"
>;
type Bounds = Pick<DOMRect, "left" | "top" | "right" | "bottom">;

/** The part of a range that the panes of the grid show. */
function visibleMark(range: Bounds, panes: readonly Pane[], zoom: number): Bounds | null {
  let left = Infinity;
  let top = Infinity;
  let right = -Infinity;
  let bottom = -Infinity;
  for (const pane of panes) {
    const x = Math.max(pane.left, (range.left - pane.viewportScrollX) * zoom);
    const y = Math.max(pane.top, (range.top - pane.viewportScrollY) * zoom);
    const endX = Math.min(
      pane.left + (pane.width ?? 0),
      (range.right - pane.viewportScrollX) * zoom,
    );
    const endY = Math.min(
      pane.top + (pane.height ?? 0),
      (range.bottom - pane.viewportScrollY) * zoom,
    );
    if (endX <= x || endY <= y) continue;
    left = Math.min(left, x);
    top = Math.min(top, y);
    right = Math.max(right, endX);
    bottom = Math.max(bottom, endY);
  }
  return right > left && bottom > top ? { left, top, right, bottom } : null;
}
