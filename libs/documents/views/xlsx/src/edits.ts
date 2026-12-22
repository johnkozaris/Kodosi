import {
  AddWorksheetMergeMutation,
  InsertColMutation,
  InsertRowMutation,
  InsertSheetMutation,
  MoveRangeMutation,
  RemoveColMutation,
  RemoveNumfmtMutation,
  RemoveRowMutation,
  RemoveSheetMutation,
  RemoveWorksheetMergeMutation,
  SetColHiddenMutation,
  SetColVisibleMutation,
  SetFrozenMutation,
  SetNumfmtMutation,
  SetRangeValuesMutation,
  SetRowHiddenMutation,
  SetRowVisibleMutation,
  SetWorksheetColWidthMutation,
  SetWorksheetNameMutation,
  SetWorksheetRowHeightMutation,
  SetWorksheetRowIsAutoHeightMutation,
} from "@univerjs/preset-sheets-core";
import { BooleanNumber, type ICellData, type IFreeze, type IRange } from "@univerjs/presets";
import type { CellChange, Change, Line } from "./change";
import type { Grid } from "./grid";
import {
  type CellReader,
  cellsOf,
  characterWidth,
  frozenOf,
  type LineInfo,
  mergeOf,
  PIXELS_PER_POINT,
  perLine,
  sized,
  wholeCell,
} from "./workbook";

type Cells = Record<string, Record<string, ICellData | null>>;

const points = (pixels: number) => pixels / PIXELS_PER_POINT;

/** What someone did in the grid, as changes of the workbook. */
export function changesOf(grid: Grid, id: string, params: Record<string, unknown>): Change[] {
  const sheet = params.subUnitId as string;
  const range = params.range as IRange;
  const ranges = (params.ranges ?? []) as IRange[];
  switch (id) {
    case SetRangeValuesMutation.id:
      return cellChange(sheet, cellsOf((params.cellValue ?? {}) as Cells, readerOf(grid, sheet)));
    case SetNumfmtMutation.id: {
      const values = Object.values((params.values ?? {}) as Record<string, { ranges: IRange[] }>);
      const formatted = values.flatMap(({ ranges }) => ranges);
      return cellChange(sheet, looksOf(grid, sheet, formatted));
    }
    case RemoveNumfmtMutation.id:
      return cellChange(sheet, looksOf(grid, sheet, ranges));
    case InsertRowMutation.id:
      return inserted(
        grid,
        "rows",
        sheet,
        range.startRow,
        range.endRow,
        params.rowInfo as LineInfo,
      );
    case InsertColMutation.id:
      return inserted(
        grid,
        "columns",
        sheet,
        range.startColumn,
        range.endColumn,
        params.colInfo as LineInfo,
      );
    case RemoveRowMutation.id:
      return [
        { kind: "rows", sheet, at: range.startRow, count: range.startRow - range.endRow - 1 },
      ];
    case RemoveColMutation.id: {
      const { startColumn: at, endColumn } = range;
      return [{ kind: "columns", sheet, at, count: at - endColumn - 1 }];
    }
    case SetWorksheetNameMutation.id:
      return [{ kind: "renameSheet", sheet, name: params.name as string }];
    case InsertSheetMutation.id: {
      const made = params.sheet as { id: string; name: string; cellData?: Cells };
      const index = params.index as number;
      return [
        { kind: "addSheet", id: made.id, name: made.name, index },
        ...cellChange(made.id, cellsOf(made.cellData ?? {}, readerOf(grid, made.id))),
      ];
    }
    case RemoveSheetMutation.id:
      return [{ kind: "removeSheet", sheet }];
    case SetWorksheetColWidthMutation.id: {
      const width = sized(params.colWidth as number, characterWidth);
      return [{ kind: "size", sheet, widths: perLine(ranges, "columns", width) }];
    }
    case SetWorksheetRowHeightMutation.id: {
      const height = sized(params.rowHeight as number, points);
      return [{ kind: "size", sheet, heights: perLine(ranges, "rows", height) }];
    }
    case SetWorksheetRowIsAutoHeightMutation.id: {
      const fits = params.autoHeightInfo as number | Record<string, number | undefined>;
      const own = (row: number) =>
        (typeof fits === "number" ? fits : fits[row]) === BooleanNumber.FALSE;
      const height = (row: number) =>
        own(row) ? points(grid.sheet(sheet)?.getRowHeight(row) ?? 0) : null;
      return [{ kind: "size", sheet, heights: perLine(ranges, "rows", height) }];
    }
    case AddWorksheetMergeMutation.id:
      return [{ kind: "merges", sheet, add: ranges.map(mergeOf) }];
    case RemoveWorksheetMergeMutation.id:
      return [{ kind: "merges", sheet, remove: ranges.map(mergeOf) }];
    case SetRowHiddenMutation.id:
    case SetRowVisibleMutation.id: {
      const hidden = id === SetRowHiddenMutation.id;
      return [{ kind: "hidden", sheet, rows: perLine(ranges, "rows", () => hidden) }];
    }
    case SetColHiddenMutation.id:
    case SetColVisibleMutation.id: {
      const hidden = id === SetColHiddenMutation.id;
      return [{ kind: "hidden", sheet, columns: perLine(ranges, "columns", () => hidden) }];
    }
    case SetFrozenMutation.id:
      return [{ kind: "freeze", sheet, ...frozenOf(params as unknown as IFreeze) }];
    case MoveRangeMutation.id:
      return [params.from, params.to].flatMap((side) => {
        const { subUnitId, value } = side as { subUnitId: string; value?: Cells };
        const reader = readerOf(grid, subUnitId);
        const cells = Object.entries(value ?? {}).flatMap(([row, columns]) =>
          Object.entries(columns).map(([column, cell]) =>
            wholeCell(Number(row), Number(column), cell, reader),
          ),
        );
        return cellChange(subUnitId, cells);
      });
    default:
      return [];
  }
}

function readerOf(grid: Grid, sheet: string): CellReader {
  return {
    look: (row, column) => grid.look(sheet, row, column),
    formula: (row, column) => grid.formula(sheet, row, column),
  };
}

function cellChange(sheet: string, cells: CellChange[]): Change[] {
  return cells.length > 0 ? [{ kind: "cells", sheet, cells }] : [];
}

function looksOf(grid: Grid, sheet: string, ranges: readonly IRange[]): CellChange[] {
  const cells: CellChange[] = [];
  for (const { startRow, endRow, startColumn, endColumn } of ranges) {
    for (let row = startRow; row <= endRow; row++) {
      for (let column = startColumn; column <= endColumn; column++) {
        cells.push(grid.look(sheet, row, column));
      }
    }
  }
  return cells;
}

/** New lines, with the sizes that the library gave them from the line beside them. */
function inserted(
  grid: Grid,
  kind: Line,
  sheet: string,
  at: number,
  end: number,
  info: LineInfo,
): Change[] {
  const sizes: Record<string, number> = {};
  for (const [offset, line] of Object.entries(info ?? {})) {
    const pixels = kind === "rows" ? line?.h : line?.w;
    if (typeof pixels !== "number") continue;
    sizes[at + Number(offset)] = kind === "rows" ? points(pixels) : characterWidth(pixels);
  }
  const lines: Change = { kind, sheet, at, count: end - at + 1 };
  if (Object.keys(sizes).length === 0) return [lines];
  if (kind === "columns") return [lines, { kind: "size", sheet, widths: sizes }];
  const heights: Change = { kind: "size", sheet, heights: sizes };
  // The library lets a new row fit its words, but the file will give it this height.
  grid.show(heights);
  return [lines, heights];
}
