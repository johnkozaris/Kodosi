import { expect, test } from "bun:test";
import {
  InsertRowMutation,
  SetFormulaCalculationNotificationMutation,
  SetRangeValuesMutation,
  UniverFormulaEnginePlugin,
  UniverSheetsFormulaPlugin,
  UniverSheetsPlugin,
} from "@univerjs/preset-sheets-core";
import {
  ICommandService,
  IUniverInstanceService,
  LocaleType,
  Univer,
  type Workbook,
} from "@univerjs/presets";
import type { Snapshot } from "./change";
import { moveTables, nameColumns, type Table, tableMutations } from "./tables";
import { WORKBOOK, workbookData } from "./workbook";

const TOTAL = [8, 2] as const;
const FORMULAS: Record<string, string> = {
  "SUM(Table1[Amount])": "2280",
  "IFERROR(SUM(table1[[#All],[Item]:[amount]]),0)": "2280",
  'INDEX(Table1[Amount],MATCH("Food",Table1[Item],0))': "460",
  "C9*2": "4560",
  "SUM(Plain)*Rate+SUM(Amounts)": "9120",
  "SUM(Table1[[#Headers],[#Data],[Amount]])": "2280",
};

/** Run the real sheet engine with a table and formulas below it. */
function open(formulas = FORMULAS, heading = "Count") {
  const rows = [
    [0, "Item", "Amount", "Note", heading],
    [7777, "Rent", 1200, "monthly", 3],
    [0, "Travel", 340, "two trips", 6],
    [0, "Software", 280, "licences", 9],
    [0, "Food", 460, "", 12],
  ];
  const cells: Snapshot["sheets"][0]["cells"] = {};
  for (const [index, row] of rows.entries()) {
    cells[index + 1] = Object.fromEntries(row.map((value, column) => [column, { value }]));
  }
  for (const [index, [formula, value]] of Object.entries(formulas).entries()) {
    cells[TOTAL[0] + index] = { [TOTAL[1]]: { formula, value: Number(value) } };
  }
  const nothing = { merges: [], widths: {}, columnStyles: {}, heights: {}, links: [] };
  const frozen = { top: 0, left: 0, rows: 0, columns: 0 };
  const shown = {
    ...nothing,
    hiddenRows: [],
    hiddenColumns: [],
    frozen,
    rows: TOTAL[0] + Object.keys(formulas).length,
    columns: 5,
  };
  const table: Table = {
    name: "Table1",
    sheet: "1",
    cells: [1, 1, 5, 4],
    columns: ["Item", "Amount", "Note", heading],
    hasHeadings: true,
    hasTotals: false,
  };
  const univer = new Univer({ locale: LocaleType.EN_US });
  univer.registerPlugins([
    [UniverFormulaEnginePlugin],
    [UniverSheetsPlugin],
    [UniverSheetsFormulaPlugin],
  ]);
  const injector = univer.__getInjector();
  const sheets = [{ id: "1", number: 1, name: "Budget", cells, ...shown }];
  const names = Object.entries({
    Plain: "Budget!$C$3:$C$6",
    Amounts: "Table1[Amount]",
    Rate: "3",
  }).map(([name, text]) => ({ name, sheetNumber: null, text }));
  const defaultFont = { name: "Arial", size: 11 };
  const snapshot = { sheets, names, tables: [table], looks: [], defaultFont, date1904: false };
  univer.createUnit(2, workbookData(snapshot));
  const commands = injector.get(ICommandService);
  const book = injector.get(IUniverInstanceService).getUnit<Workbook>(WORKBOOK);
  if (!book) throw new Error("no workbook");
  const matrix = book.getSheetBySheetId("1")?.getCellMatrix();

  let tables: readonly Table[] = [];
  /** Runs mutations, and waits until the library has worked out what follows from them. */
  const run = async (mutations: { id: string; params: object }[]) => {
    const worked = Promise.withResolvers<void>();
    const ended = commands.onCommandExecuted(({ id, params }) => {
      if (id !== SetFormulaCalculationNotificationMutation.id) return;
      if ("functionsExecutedState" in (params ?? {})) worked.resolve();
    });
    for (const { id, params } of mutations) commands.syncExecuteCommand(id, params);
    await worked.promise;
    await Bun.sleep(0);
    ended.dispose();
  };
  /** The tables are these from now on. */
  const learned = (now: readonly Table[]) => {
    const mutations = tableMutations(tables, now);
    tables = now;
    return mutations;
  };
  return {
    opened: () => run(learned([table])),
    /** A row comes in, and the table goes along. */
    insertRow(row: number) {
      const range = { startRow: row, endRow: row, startColumn: 0, endColumn: 9 };
      const params = { unitId: WORKBOOK, subUnitId: "1", range };
      const now = moveTables(tables, { kind: "rows", sheet: "1", at: row, count: 1 });
      return run([{ id: InsertRowMutation.id, params }, ...learned(now)]);
    },
    /** The table loses a column or gets one, while the cells stay as they are. */
    moveColumn(at: number, count: number) {
      const now = moveTables(tables, { kind: "columns", sheet: "1", at, count });
      return run(learned(nameColumns(now, book)));
    },
    set(row: number, column: number, value: number | string) {
      const cellValue = { [row]: { [column]: { v: value } } };
      const params = { unitId: WORKBOOK, subUnitId: "1", cellValue };
      return run([{ id: SetRangeValuesMutation.id, params }]);
    },
    results(first: number = TOTAL[0]) {
      return Object.keys(formulas).map((_, index) =>
        String(matrix?.getValue(first + index, TOTAL[1])?.v),
      );
    },
  };
}

test("a total over a table or a name follows its amounts, and the table its rows and columns", async () => {
  const sheet = open();
  await sheet.opened();
  expect(sheet.results()).toEqual(Object.values(FORMULAS));
  await sheet.set(2, 2, 1300);
  expect(sheet.results()).toEqual(["2380", "2380", "460", "4760", "9520", "2380"]);
  await sheet.insertRow(3);
  await sheet.set(3, 2, 100);
  const totals = () => sheet.results(TOTAL[0] + 1);
  expect(totals()[0]).toBe("2480");
  expect(totals()[5]).toBe("2480");
  // Removing Amount must not redirect the formula to the column before the table.
  await sheet.moveColumn(2, -1);
  await sheet.set(2, 0, 8888);
  for (const result of [0, 2]) expect(totals()[result]).toStartWith("#");
  // It comes back, and is called by its heading.
  await sheet.moveColumn(2, 1);
  expect(totals().slice(0, 3)).toEqual(["2480", "2480", "460"]);
}, 30_000);

test("text positions after an edit match the saved workbook", async () => {
  const sheet = open({
    "LEN(A6)": "0",
    "LENB(A6)": "0",
    'SEARCH("!",A6)': "0",
    'SEARCHB("!",A6)': "0",
    'IFERROR(SEARCH("?!",A6),0)': "0",
    'MID(A6,FIND("!",A6,9),1)': "0",
    'REPLACE(A6,LEN(A6),1,".")': "0",
  });
  await sheet.opened();
  await sheet.set(5, 0, "Launch 🚀!");
  expect(sheet.results()).toEqual(["9", "10", "9", "10", "0", "!", "Launch 🚀."]);
});

test("escaped table headings recalculate instead of returning a saved value or the IFERROR fallback", async () => {
  for (const [heading, column] of [
    ["# of units", "'# of units"],
    ["#OfItems", "'#OfItems"],
    ["Order #", "Order '#"],
    ["Price [EUR]", "Price '[EUR']"],
    ["Size [cm", "Size '[cm"],
    ["Total]", "Total']"],
  ] as const) {
    const sheet = open(
      {
        [`SUM(Table1[${column}])`]: "0",
        [`IFERROR(SUM(Table1[${column}]),0)`]: "0",
        [`SUM(Table1[[#Data],[${column}]])`]: "0",
        [`SUM(Table1[[${column}]:[${column}]])`]: "0",
      },
      heading,
    );
    await sheet.opened();
    expect(sheet.results()).toEqual(["30", "30", "30", "30"]);
    await sheet.set(2, 4, 4);
    expect(sheet.results()).toEqual(["31", "31", "31", "31"]);
  }
}, 30_000);
