import {
  CellValueType,
  getOriginCellValue,
  type ICellData,
  type IObjectMatrixPrimitiveType,
  type Nullable,
} from "@univerjs/presets";
import type { Cell, CellChange, Change } from "./change";
import { toUniver } from "./look";
import { isKnown } from "./tables";

export type CellUpdate = Extract<Change, { kind: "cells" | "clear" | "format" | "columnStyle" }>;
type Matrix = IObjectMatrixPrimitiveType<Nullable<ICellData>>;
type Rows<T> = Record<number, Record<number, T>>;
const EXCEL_ROWS = 1_048_576;

// Single-click typing and pasted rich text may live in the editor document while v is null.
export function cellValue(cell: Nullable<ICellData>): string | number | boolean | null {
  const value = getOriginCellValue(cell);
  if (value == null || value === "") return null;
  return cell?.t === CellValueType.BOOLEAN ? Boolean(value) : value;
}

export function cellOf(cell: Cell): ICellData {
  const shown: ICellData = {};
  const value = cell.value;
  if (typeof value === "boolean") {
    shown.v = value ? 1 : 0;
    shown.t = CellValueType.BOOLEAN;
  } else if (typeof value === "object") {
    shown.v = value.error;
    shown.t = CellValueType.STRING;
  } else if (typeof value === "string") {
    shown.v = value;
    shown.t = CellValueType.STRING;
  } else if (value !== undefined) {
    shown.v = value;
  }
  if (cell.formula) shown.f = `=${cell.formula}`;
  if (cell.style !== undefined) shown.s = String(cell.style);
  return shown;
}

/** The formula of a cell, in the words of the library. Cells that were filled together share one. */
function formulaOf(cell: Nullable<ICellData>): ICellData {
  const formula: ICellData = {};
  if (cell?.f != null) formula.f = cell.f;
  if (cell?.si != null) formula.si = cell.si;
  return formula;
}

/** Whether a result stays as it came: the library cannot work it out, or its formula stays what it was. */
export function keepsResult({ row, column, formula, value }: CellChange, matrix: Matrix): boolean {
  if (value == null) return false;
  if (formula === undefined) return Object.keys(formulaOf(matrix[row]?.[column])).length > 0;
  return Boolean(formula?.includes("[")) && !isKnown(formula ?? "");
}

export function wholeColumns(change: CellUpdate): boolean {
  return change.kind === "format" && change.range[0] === 0 && change.range[2] === EXCEL_ROWS - 1;
}

/** What changes from here will say about each cell: its content, its look or both. */
function pending(sheet: string, changes: readonly Change[]) {
  const edits: Rows<{ content?: boolean; style?: boolean }> = {};
  for (const change of changes) {
    if (change.kind !== "cells" || change.sheet !== sheet) continue;
    for (const cell of change.cells) {
      const fields = ((edits[cell.row] ??= {})[cell.column] ??= {});
      if (cell.value !== undefined || cell.formula !== undefined) fields.content = true;
      if (cell.style !== undefined || cell.look) fields.style = true;
    }
  }
  return edits;
}

export function cellPatch(
  change: CellUpdate,
  waiting: readonly Change[],
  matrix: Matrix,
  style: string | null,
): Rows<ICellData> {
  const patch: Rows<ICellData> = {};
  const local = waiting.length > 0 ? pending(change.sheet, waiting) : null;
  const put = (row: number, column: number, cell: ICellData) => {
    const held = local?.[row]?.[column];
    if (held?.content) {
      if (held.style || cell.s === undefined) return;
      cell = { s: cell.s };
    } else if (held?.style) {
      if (cell.v === undefined && cell.f === undefined) return;
      const { s: _, ...content } = cell;
      cell = content;
    }
    if ((cell.v !== undefined || cell.f !== undefined) && matrix[row]?.[column]?.p) cell.p = null;
    (patch[row] ??= {})[column] = cell;
  };

  if (change.kind === "columnStyle") return patch;
  if (change.kind === "cells") {
    for (const cell of change.cells) {
      const shown: ICellData = {};
      if (cell.value === null) Object.assign(shown, { v: null, t: null });
      else if (cell.value !== undefined) Object.assign(shown, cellOf({ value: cell.value }));
      if (cell.formula !== undefined) shown.f = cell.formula ? `=${cell.formula}` : null;
      // A formula that lost its result is worked out again. Unnamed, the library would drop it.
      else if (cell.value === null)
        Object.assign(shown, formulaOf(matrix[cell.row]?.[cell.column]));
      if (cell.style !== undefined) shown.s = cell.style === null ? null : String(cell.style);
      else if (cell.look) shown.s = toUniver(cell.look);
      put(cell.row, cell.column, shown);
    }
    return patch;
  }

  const [top, left, bottom, right] = change.range;
  if (change.kind === "format" && !wholeColumns(change)) {
    for (let row = top; row <= bottom; row++) {
      for (let column = left; column <= right; column++) put(row, column, { s: style });
    }
    return patch;
  }

  for (const key in matrix) {
    const row = Number(key);
    if (row < top || row > bottom) continue;
    const line = matrix[row];
    for (const index in line) {
      const column = Number(index);
      if (column < left || column > right) continue;
      const cell = line[column];
      if (!cell) continue;
      if (change.kind === "format") put(row, column, { s: style });
      else if (cell.v != null || cell.f != null || cell.si != null || cell.p) {
        put(row, column, { v: null, t: null, f: null, si: null });
      }
    }
  }
  return patch;
}
