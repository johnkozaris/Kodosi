import { expect, test } from "bun:test";
import { type CellUpdate, cellPatch, cellValue, keepsResult } from "./cells";
import { type Change, moveChange, SheetFitting, typedIn } from "./change";

test("typing that arrived in the rich text body survives submission and can be cleared", () => {
  const typed = {
    p: { id: "cell", documentStyle: {}, body: { dataStream: "edited locally\r\n" } },
    v: null,
  };
  expect(cellValue(typed)).toBe("edited locally");
  const clear: CellUpdate = { kind: "clear", sheet: "s", range: [0, 0, 0, 0] };
  expect(cellPatch(clear, [], { 0: { 0: typed } }, null)[0]?.[0]?.p).toBeNull();
});

test("a local edit only masks matching fields of an incoming range", () => {
  const cell = { row: 0, column: 1 };
  const typing: CellUpdate = { kind: "cells", sheet: "s", cells: [{ ...cell, value: "draft" }] };
  const painting: CellUpdate = {
    kind: "cells",
    sheet: "s",
    cells: [{ ...cell, look: { bold: true } }],
  };
  const style: CellUpdate = {
    kind: "format",
    sheet: "s",
    range: [0, 1, 0, 1],
    look: { italic: true },
  };
  const clear: CellUpdate = { kind: "clear", sheet: "s", range: [0, 0, 1048575, 16383] };
  const data = { 0: { 1: { v: "draft" } } };
  expect(cellPatch(style, [typing], data, "new")).toEqual({ 0: { 1: { s: "new" } } });
  expect(cellPatch(style, [painting], data, "new")).toEqual({});
  expect(cellPatch(clear, [typing], data, null)).toEqual({});
  expect(cellPatch(clear, [painting], data, null)).toEqual({
    0: { 1: { v: null, t: null, f: null, si: null } },
  });
  const both: CellUpdate = { kind: "cells", sheet: "s", cells: [{ ...cell, value: 3, style: 2 }] };
  expect(cellPatch(both, [typing, painting], data, null)).toEqual({});
});

test("a formula stays when another program saves only another result of it, or none", () => {
  const data = { 0: { 0: { v: 3, f: "=B2*3" }, 1: { v: 3, si: "shared" }, 2: { v: 3 } } };
  const saved = (column: number) => keepsResult({ row: 0, column, value: 6 }, data);
  expect([saved(0), saved(1), saved(2)]).toEqual([true, true, false]);
  const cells = [0, 1].map((column) => ({ row: 0, column, value: null }));
  expect(cellPatch({ kind: "cells", sheet: "s", cells }, [], data, null)).toEqual({
    0: { 0: { v: null, t: null, f: "=B2*3" }, 1: { v: null, t: null, si: "shared" } },
  });
});

test("an unsent edit keeps the old formatting when a workbook reuses a style number", () => {
  const previous = [{ font: "Calibri" }, { italic: true }, { bold: true }];
  const fitting = new SheetFitting(["s"], previous, [{ font: "Calibri" }, { underline: true }]);
  const cells = [
    { row: 0, column: 0, style: 0 },
    { row: 1, column: 0, value: "draft", style: 1 },
    { row: 2, column: 0, style: 2 },
    { row: 3, column: 0, style: null },
  ];
  expect(fitting.fit({ kind: "cells", sheet: "s", cells })).toEqual({
    kind: "cells",
    sheet: "s",
    cells: [
      { row: 0, column: 0, style: 0 },
      { row: 1, column: 0, value: "draft", look: { italic: true } },
      { row: 2, column: 0, look: { bold: true } },
      { row: 3, column: 0, style: null },
    ],
  });
});

test("what was typed can still be read when its edits no longer fit the file", () => {
  const typed = (sheet: string, ...cells: object[]) =>
    ({
      kind: "cells",
      sheet,
      cells: cells.map((cell) => ({ row: 0, column: 0, ...cell })),
    }) as Change;
  const deleted: Change = { kind: "rows", sheet: "s", at: 4, count: -1 };
  const first = typed("s", { value: "first" });
  const others = [
    typed("s", { value: 0 }, { value: null }),
    typed("s", { formula: "A1+1", value: 2 }),
  ];
  expect(typedIn([first, deleted, ...others])).toBe("first\n0\n=A1+1");
  const fitting = new SheetFitting(["s"], [], []);
  fitting.fit(typed("s", { value: "stays" }));
  fitting.fit(typed("gone", { value: "in a removed sheet" }));
  expect(typedIn(fitting.lost)).toBe("in a removed sheet");
});

test("what waits for the host follows the lines and sheets that others move first", () => {
  const typed: Change = {
    kind: "cells",
    sheet: "s",
    cells: [
      { row: 1, column: 0, value: "above" },
      { row: 4, column: 0, value: "gone" },
      { row: 6, column: 0, value: "below" },
    ],
  };
  const lines: Change = { kind: "rows", sheet: "s", at: 4, count: -2 };
  expect(moveChange(typed, lines)).toEqual({
    ...typed,
    cells: [
      { row: 1, column: 0, value: "above" },
      { row: 4, column: 0, value: "below" },
    ],
  });
  const merges: Change = {
    kind: "merges",
    sheet: "s",
    add: [
      [2, 0, 4, 1],
      [4, 0, 5, 1],
      [5, 0, 7, 0],
      [3, 0, 4, 0],
    ],
  };
  expect(moveChange(merges, lines)).toEqual({
    ...merges,
    add: [
      [2, 0, 3, 1],
      [4, 0, 5, 0],
    ],
    remove: [],
  });
  expect(moveChange(typed, { kind: "removeSheet", sheet: "s" })).toBeNull();
  expect(moveChange(typed, { kind: "removeSheet", sheet: "other" })).toBe(typed);
});
