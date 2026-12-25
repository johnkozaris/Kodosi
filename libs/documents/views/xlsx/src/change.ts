import type { LinkTarget } from "./links";
import type { Look } from "./look";
import type { DefinedName } from "./names";
import type { Table } from "./tables";

type Value = number | boolean | string | { error: string };

export interface Cell {
  value?: Value;
  formula?: string;
  style?: number;
}

export interface Sheet {
  id: string;
  /** What the file calls it. */
  number: number;
  name: string;
  rows: number;
  columns: number;
  cells: Record<string, Record<string, Cell>>;
  merges: [number, number, number, number][];
  widths: Record<string, number>;
  columnStyles: Record<string, number>;
  heights: Record<string, number>;
  hiddenRows: number[];
  hiddenColumns: number[];
  frozen: Frozen;
  links: { ranges: string; to: LinkTarget }[];
}

export interface Frozen {
  top: number;
  left: number;
  rows: number;
  columns: number;
}

export interface Snapshot {
  sheets: Sheet[];
  names: DefinedName[];
  tables: Table[];
  looks: Look[];
  defaultFont: { name: string; size: number };
  date1904: boolean;
}

export interface CellChange {
  row: number;
  column: number;
  value?: Value | null;
  formula?: string | null;
  style?: number | null;
  look?: Look;
}

export type Line = "rows" | "columns";

export type Change =
  | { kind: "cells"; sheet: string; cells: CellChange[] }
  | { kind: "columnStyle"; sheet: string; column: number; look: Look | null; style?: number | null }
  | { kind: "clear"; sheet: string; range: Bounds }
  | { kind: "format"; sheet: string; range: Bounds; look: Look; style?: number }
  | { kind: Line; sheet: string; at: number; count: number }
  | { kind: "addSheet"; id: string; name: string; index?: number }
  | { kind: "renameSheet"; sheet: string; name: string }
  | { kind: "removeSheet"; sheet: string }
  | {
      kind: "size";
      sheet: string;
      widths?: Record<string, number | null>;
      heights?: Record<string, number | null>;
    }
  | { kind: "merges"; sheet: string; add?: Merge[]; remove?: Merge[] }
  | {
      kind: "hidden";
      sheet: string;
      rows?: Record<string, boolean>;
      columns?: Record<string, boolean>;
    }
  | ({ kind: "freeze"; sheet: string } & Frozen)
  | { kind: "workbook"; order?: number[]; names?: DefinedName[]; tables?: Table[] };

export type Bounds = [number, number, number, number];
export type Merge = Bounds;

export interface Place {
  sheet?: string;
  row?: number;
  column?: number;
  endRow?: number;
  endColumn?: number;
  editing?: boolean;
}

export function moveLine(line: number, at: number, count: number): number | null {
  if (line < at) return line;
  if (count > 0) return line + count;
  return line < at - count ? null : line + count;
}

export function moveFrozen(frozen: Frozen, kind: Line, at: number, count: number): Frozen {
  const [start, lines] =
    kind === "rows" ? (["top", "rows"] as const) : (["left", "columns"] as const);
  const end = frozen[start] + frozen[lines];
  if (frozen[lines] === 0 || at >= end) return frozen;
  if (count > 0) return { ...frozen, [lines]: frozen[lines] + count };
  const gone = Math.min(end, at - count) - at;
  const kept = Math.max(frozen[lines] - gone, 1);
  return { ...frozen, [start]: Math.max(end - gone, 1) - kept, [lines]: kept };
}

function moveKeys<V>(record: Record<string, V>, at: number, count: number): Record<string, V> {
  return Object.fromEntries(
    Object.entries(record).flatMap(([line, value]) => {
      const moved = moveLine(Number(line), at, count);
      return moved === null ? [] : [[String(moved), value]];
    }),
  );
}

/** What waits for the host, after a change that others made before it. */
export function moveChange(change: Change, first: Change): Change | null {
  if (!("sheet" in change) || !("sheet" in first) || change.sheet !== first.sheet) return change;
  if (first.kind === "removeSheet") return null;
  if (first.kind !== "rows" && first.kind !== "columns") return change;
  const { kind, at, count } = first;
  const line = (line: number) => moveLine(line, at, count);
  switch (change.kind) {
    case "cells": {
      const key = kind === "rows" ? "row" : "column";
      const cells = change.cells.flatMap((cell) => {
        const moved = line(cell[key]);
        return moved === null ? [] : [{ ...cell, [key]: moved }];
      });
      return cells.length > 0 ? { ...change, cells } : null;
    }
    case "rows":
    case "columns": {
      const moved = change.kind === kind ? line(change.at) : change.at;
      return moved === null ? null : { ...change, at: moved };
    }
    case "size": {
      const key = kind === "rows" ? "heights" : "widths";
      const sizes = change[key];
      return sizes ? { ...change, [key]: moveKeys(sizes, at, count) } : change;
    }
    case "hidden": {
      const lines = change[kind];
      if (!lines) return change;
      const moved = { ...change, [kind]: moveKeys(lines, at, count) };
      const left = Object.keys(moved.rows ?? {}).length + Object.keys(moved.columns ?? {}).length;
      return left > 0 ? moved : null;
    }
    case "freeze":
      return { ...change, ...moveFrozen(change, kind, at, count) };
    case "merges": {
      const moved = (merges: Merge[] = []) =>
        merges.flatMap((merge) => {
          const place = moveBounds(merge, kind, at, count);
          // One of a single cell is none.
          const isOne = place?.[0] === place?.[2] && place?.[1] === place?.[3];
          return place && !isOne ? [place] : [];
        });
      const add = moved(change.add);
      const remove = moved(change.remove);
      return add.length + remove.length > 0 ? { ...change, add, remove } : null;
    }
    default:
      return change;
  }
}

/** A block of cells after lines came or went. One that loses lines at its edge shrinks. */
export function moveBounds(block: Bounds, kind: Line, at: number, count: number): Bounds | null {
  const [top, left, bottom, right] = block;
  const [start, end] = kind === "rows" ? [top, bottom] : [left, right];
  const first = moveLine(start, at, count);
  const last = moveLine(end, at, count);
  if (first === null && last === null) return null;
  const from = first ?? at;
  const to = last ?? at - 1;
  return kind === "rows" ? [from, left, to, right] : [top, from, bottom, to];
}

function sameLook(a: Look | undefined, b: Look | undefined): boolean {
  return a === b || JSON.stringify(a) === JSON.stringify(b);
}

export class SheetFitting {
  private readonly held: Set<string>;
  readonly lost: Change[] = [];

  private readonly old: readonly (Look | undefined)[];
  private readonly current: readonly Look[];
  private readonly moved = new Map<number, Look | undefined>();

  constructor(
    sheets: Iterable<string>,
    previous: readonly (Look | undefined)[],
    current: readonly Look[],
  ) {
    this.held = new Set(sheets);
    this.old = previous;
    this.current = current;
  }

  private restoreStyle(cell: CellChange): CellChange {
    const index = cell.style;
    if (index == null || cell.look) return cell;
    if (!this.moved.has(index)) {
      const previous = this.old[index];
      this.moved.set(index, sameLook(previous, this.current[index]) ? undefined : previous);
    }
    const look = this.moved.get(index);
    if (!look) return cell;
    const { style: _, ...data } = cell;
    return { ...data, look };
  }

  fit(change: Change): Change | null {
    switch (change.kind) {
      case "cells":
        if (!this.held.has(change.sheet)) return this.gone(change);
        return { ...change, cells: change.cells.map((cell) => this.restoreStyle(cell)) };
      case "addSheet":
        if (this.held.has(change.id)) return null;
        this.held.add(change.id);
        return change;
      case "removeSheet":
        if (!this.held.has(change.sheet)) return null;
        if (this.held.size === 1) return this.gone(change);
        this.held.delete(change.sheet);
        return change;
      default:
        return !("sheet" in change) || this.held.has(change.sheet) ? change : this.gone(change);
    }
  }

  private gone(change: Change): null {
    this.lost.push(change);
    return null;
  }
}

/** What was typed in these edits, each cell on its own line. */
export function typedIn(changes: readonly Change[]): string {
  return changes
    .flatMap((change) => (change.kind === "cells" ? change.cells : []))
    .flatMap(({ value, formula }) => {
      if (formula) return `=${formula}`;
      if (value == null) return [];
      return typeof value === "object" ? value.error : String(value);
    })
    .join("\n");
}

export function movesLines({ kind }: Change): boolean {
  return kind === "rows" || kind === "columns";
}

export function movePlace(place: Place, change: Change): Place {
  if ((change.kind !== "rows" && change.kind !== "columns") || change.sheet !== place.sheet) {
    return place;
  }
  const keys =
    change.kind === "rows" ? (["row", "endRow"] as const) : (["column", "endColumn"] as const);
  const moved = { ...place };
  for (const key of keys) {
    const line = place[key];
    if (line !== undefined) moved[key] = moveLine(line, change.at, change.count) ?? change.at;
  }
  return moved;
}

/** Whether a change says something else about the cell that someone types in. */
export function touches(change: Change, sheet: string, row: number, column: number): boolean {
  if (!("sheet" in change) || change.sheet !== sheet) return false;
  switch (change.kind) {
    case "cells":
      return change.cells.some((cell) => cell.row === row && cell.column === column);
    case "columnStyle":
      return change.column === column;
    case "clear":
    case "format": {
      const [top, left, bottom, right] = change.range;
      return top <= row && row <= bottom && left <= column && column <= right;
    }
    case "rows":
      return moveLine(row, change.at, change.count) !== row;
    case "columns":
      return moveLine(column, change.at, change.count) !== column;
    case "removeSheet":
      return true;
    default:
      return false;
  }
}

export function hides(change: Change, sheet: string, kind: Line, line: number): boolean {
  return change.kind === "hidden" && change.sheet === sheet && String(line) in (change[kind] ?? {});
}
