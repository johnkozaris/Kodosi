import {
  BooleanNumber,
  DateSystem,
  type ICellData,
  type IFreeze,
  type IRange,
  type IStyleData,
  type IWorkbookData,
  LocaleType,
} from "@univerjs/presets";
import { cellOf, cellValue } from "./cells";
import type { CellChange, Frozen, Line, Merge, Snapshot } from "./change";
import { toUniver } from "./look";
import { namesOf } from "./names";

export interface CellReader {
  look(row: number, column: number): CellChange;
  formula(row: number, column: number): string | null;
}

export type LineInfo = Record<string, { h?: number; w?: number } | undefined> | undefined;

export const WORKBOOK = "workbook";
const SPARE_ROWS = 100;
const SPARE_COLUMNS = 10;
export const MIN_ROWS = 200;
export const MIN_COLUMNS = 26;
const PIXELS_PER_CHARACTER = 7;
const WIDTH_PADDING = 5;
export const PIXELS_PER_POINT = 4 / 3;
export const NOTHING_FROZEN: Frozen = { top: 0, left: 0, rows: 0, columns: 0 };

export function pixelWidth(characters: number): number {
  return Math.round(characters * PIXELS_PER_CHARACTER + WIDTH_PADDING);
}

export function characterWidth(pixels: number): number {
  return (pixels - WIDTH_PADDING) / PIXELS_PER_CHARACTER;
}

export function frozenOf({ startRow, startColumn, ySplit, xSplit }: IFreeze): Frozen {
  return {
    top: ySplit > 0 ? Math.max(startRow - ySplit, 0) : 0,
    left: xSplit > 0 ? Math.max(startColumn - xSplit, 0) : 0,
    rows: ySplit,
    columns: xSplit,
  };
}

export function univerFreeze({ top, left, rows, columns }: Frozen): IFreeze {
  return {
    startRow: rows > 0 ? top + rows : -1,
    startColumn: columns > 0 ? left + columns : -1,
    ySplit: rows,
    xSplit: columns,
  };
}

export function isFrozen({ rows, columns }: Frozen): boolean {
  return rows > 0 || columns > 0;
}

function lineData(
  sizes: Record<string, number>,
  size: (value: number) => object,
  hidden: readonly number[],
  styles: Record<string, number> = {},
): Record<string, object> {
  const data: Record<string, object> = Object.fromEntries(
    Object.entries(sizes).map(([line, value]) => [line, size(value)]),
  );
  for (const line of hidden) data[line] = { ...data[line], hd: BooleanNumber.TRUE };
  for (const [line, style] of Object.entries(styles))
    data[line] = { ...data[line], s: String(style) };
  return data;
}

export function lineRange(kind: Line, line: number): IRange {
  return kind === "rows"
    ? { startRow: line, endRow: line, startColumn: 0, endColumn: 0 }
    : { startRow: 0, endRow: 0, startColumn: line, endColumn: line };
}

export function workbookData(snapshot: Snapshot): IWorkbookData {
  const styles: Record<string, IStyleData> = {
    normal: { ff: snapshot.defaultFont.name, fs: snapshot.defaultFont.size },
  };
  for (const [index, look] of snapshot.looks.entries()) styles[String(index)] = toUniver(look);
  const sheets: IWorkbookData["sheets"] = {};
  for (const sheet of snapshot.sheets) {
    const cellData: Record<string, Record<string, ICellData>> = {};
    for (const [row, cells] of Object.entries(sheet.cells)) {
      cellData[row] = Object.fromEntries(
        Object.entries(cells).map(([column, cell]) => [column, cellOf(cell)]),
      );
    }
    sheets[sheet.id] = {
      id: sheet.id,
      name: sheet.name,
      defaultStyle: "normal",
      rowCount: Math.max(sheet.rows + SPARE_ROWS, MIN_ROWS),
      columnCount: Math.max(sheet.columns + SPARE_COLUMNS, MIN_COLUMNS),
      cellData,
      mergeData: sheet.merges.map(mergeRange),
      columnData: lineData(
        sheet.widths,
        (width) => ({ w: pixelWidth(width) }),
        sheet.hiddenColumns,
        sheet.columnStyles,
      ),
      rowData: lineData(
        sheet.heights,
        (height) => ({ h: height * PIXELS_PER_POINT, ia: BooleanNumber.FALSE }),
        sheet.hiddenRows,
      ),
      freeze: univerFreeze(sheet.frozen),
    };
  }
  return {
    id: WORKBOOK,
    name: WORKBOOK,
    appVersion: "1",
    locale: LocaleType.EN_US,
    dateSystem: snapshot.date1904 ? DateSystem.Date1904 : DateSystem.Date1900,
    sheetOrder: snapshot.sheets.map((sheet) => sheet.id),
    styles,
    sheets,
    // Under this name the library looks for them. Told later, it would work out every formula that uses one.
    resources: [
      {
        name: "SHEET_DEFINED_NAME_PLUGIN",
        data: JSON.stringify(namesOf(snapshot.names, snapshot.sheets)),
      },
    ],
  };
}

export function mergeRange([startRow, startColumn, endRow, endColumn]: Merge): IRange {
  return { startRow, startColumn, endRow, endColumn };
}

export function mergeOf(range: IRange): Merge {
  return [range.startRow, range.startColumn, range.endRow, range.endColumn];
}

export function wholeCell(
  row: number,
  column: number,
  cell: ICellData | null | undefined,
  reader: CellReader,
): CellChange {
  return {
    ...reader.look(row, column),
    value: cellValue(cell),
    formula: reader.formula(row, column),
  };
}

function cellChange(
  row: number,
  column: number,
  cell: ICellData | null,
  reader: CellReader,
): CellChange {
  const change: CellChange = cell && "s" in cell ? reader.look(row, column) : { row, column };
  if (cell === null || "v" in cell || cell.p) change.value = cellValue(cell);
  if (cell === null || "f" in cell || "si" in cell) change.formula = reader.formula(row, column);
  if (cell === null) change.style = null;
  return change;
}

export function cellsOf(
  rows: Record<string, Record<string, ICellData | null>>,
  reader: CellReader,
): CellChange[] {
  return Object.entries(rows).flatMap(([row, columns]) =>
    Object.entries(columns).map(([column, cell]) =>
      cellChange(Number(row), Number(column), cell, reader),
    ),
  );
}

export function perLine<V>(
  ranges: readonly IRange[],
  kind: Line,
  value: (line: number) => V | undefined,
): Record<string, V> {
  const [start, end] =
    kind === "rows" ? (["startRow", "endRow"] as const) : (["startColumn", "endColumn"] as const);
  const out: Record<string, V> = {};
  for (const range of ranges) {
    for (let line = range[start]; line <= range[end]; line++) {
      const found = value(line);
      if (found !== undefined) out[line] = found;
    }
  }
  return out;
}

export function sized(
  size: number | Record<string, number | null | undefined>,
  convert: (pixels: number) => number,
): (line: number) => number | undefined {
  return (line) => {
    const pixels = typeof size === "number" ? size : size[line];
    return typeof pixels === "number" ? convert(pixels) : undefined;
  };
}
