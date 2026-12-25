import {
  type ISuperTable,
  RemoveSuperTableMutation,
  SetSuperTableMutation,
  SetTriggerFormulaCalculationStartMutation,
  SuperTableService,
} from "@univerjs/engine-formula";
import type { Workbook } from "@univerjs/presets";
import { type Bounds, type Change, moveBounds, moveLine } from "./change";
import { mergeRange, WORKBOOK } from "./workbook";

/** A table of a sheet, whose cells a formula can name: `Table1[Amount]`. */
export interface Table {
  name: string;
  sheet: string;
  cells: Bounds;
  columns: string[];
  hasHeadings: boolean;
  hasTotals: boolean;
}

/** What the library cannot work out: cells of another file, signs in the name of a column, and two parts of a table. */
const BEYOND = /\[[^[\]]+\][\w .'-]*!|'[[\]#]|\],\s*\[#/;

/** Whether the library works out a formula over a table. For the others, the result of the file stays. */
export function isKnown(formula: string): boolean {
  return !BEYOND.test(formula);
}

/** The tables after lines or a sheet came or went. A new column has no name yet. */
export function moveTables(tables: readonly Table[], change: Change): readonly Table[] {
  if (change.kind === "removeSheet") return tables.filter(({ sheet }) => sheet !== change.sheet);
  if (change.kind !== "rows" && change.kind !== "columns") return tables;
  const { kind, sheet, at, count } = change;
  if (!tables.some((table) => table.sheet === sheet)) return tables;
  return tables.flatMap((table) => {
    if (table.sheet !== sheet) return table;
    const cells = moveBounds(table.cells, kind, at, count);
    if (!cells) return [];
    const [top, left, bottom] = table.cells;
    if (kind === "rows") {
      const hasHeadings = table.hasHeadings && moveLine(top, at, count) !== null;
      const hasTotals = table.hasTotals && moveLine(bottom, at, count) !== null;
      return { ...table, cells, hasHeadings, hasTotals };
    }
    const columns = Array.from({ length: cells[3] - cells[1] + 1 }, () => "");
    for (const [index, name] of table.columns.entries()) {
      const column = moveLine(left + index, at, count);
      if (column !== null) columns[column - cells[1]] = name;
    }
    return { ...table, cells, columns };
  });
}

/** A column that came in, or came back, is called by its heading unless another one has that name. */
export function nameColumns(tables: readonly Table[], book: Workbook): readonly Table[] {
  let isNamed = false;
  const named = tables.map((table) => {
    const [top, left] = table.cells;
    const columns = [...table.columns];
    for (const [index, name] of columns.entries()) {
      if (name || !table.hasHeadings) continue;
      const heading = book.getSheetBySheetId(table.sheet)?.getCell(top, left + index)?.v;
      if (heading == null || columns.includes(String(heading))) continue;
      columns[index] = String(heading);
      isNamed = true;
    }
    return { ...table, columns };
  });
  return isNamed ? named : tables;
}

/** Tells the library where the tables are now, and has it work out the formulas over them. */
export function tableMutations(book: Workbook, old: readonly Table[], tables: readonly Table[]) {
  const gone = old.filter(({ name }) => !tables.some((table) => table.name === name));
  const place = (name: string) => ({ unitId: WORKBOOK, tableName: name });
  const dirtyRanges = book.getSheets().flatMap((sheet) => {
    const formulas: object[] = [];
    sheet.getCellMatrix().forValue((row, column, cell) => {
      if (!cell?.f?.includes("[") || !isKnown(cell.f)) return;
      const range = mergeRange([row, column, row, column]);
      formulas.push({ unitId: WORKBOOK, sheetId: sheet.getSheetId(), range });
    });
    return formulas;
  });
  return [
    ...gone.map(({ name }) => ({ id: RemoveSuperTableMutation.id, params: place(name) })),
    ...tables.map(({ name, sheet, cells, columns, hasHeadings, hasTotals }) => {
      const titleMap = new Map(columns.map((title, index) => [title, index]));
      const range = mergeRange(cells);
      const facts = { showHeader: hasHeadings, showFooter: hasTotals };
      const reference = { sheetId: sheet, range, titleMap, ...facts };
      return { id: SetSuperTableMutation.id, params: { ...place(name), reference } };
    }),
    { id: SetTriggerFormulaCalculationStartMutation.id, params: { dirtyRanges } },
  ];
}

/** The library takes the column before a table for a name that the table does not have. No sheet has this one. */
const NOWHERE = 16_384;

class Titles extends Map<string, number> {
  override get(title: string): number | undefined {
    // The library asks for a range of columns as if it were one name.
    if (title.includes("]:[")) return undefined;
    return super.get(title.trim().toLowerCase()) ?? NOWHERE;
  }
}

/** The tables of the library, in which a formula finds a column as Excel does. */
export class Tables extends SuperTableService {
  override registerTable(unit: string, name: string, table: ISuperTable): void {
    const titles = [...table.titleMap].map(([title, column]): [string, number] => [
      title.trim().toLowerCase(),
      column,
    ]);
    super.registerTable(unit, name, { ...table, titleMap: new Titles(titles) });
  }
}
