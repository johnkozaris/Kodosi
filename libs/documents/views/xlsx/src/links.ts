import { type Change, moveLine, type Sheet } from "./change";

export type LinkTarget = { href: string } | { location: string };

interface Range {
  row: number;
  column: number;
  endRow: number;
  endColumn: number;
}

export interface SheetLink extends Range {
  sheet: string;
  to: LinkTarget;
}

/** The range that a name such as B2:C4 or $A$1 stands for. */
export function rangeOf(name: string): Range | null {
  const cells = name.replaceAll("$", "").split(":").map(cellOf);
  const [first, last = first] = cells;
  if (!first || !last || cells.length > 2) return null;
  return {
    row: Math.min(first.row, last.row),
    column: Math.min(first.column, last.column),
    endRow: Math.max(first.row, last.row),
    endColumn: Math.max(first.column, last.column),
  };
}

function cellOf(name: string): { row: number; column: number } | null {
  const found = /^([A-Za-z]{1,3})([1-9][0-9]*)$/.exec(name);
  if (!found) return null;
  const column = [...(found[1] ?? "").toUpperCase()].reduce(
    (sum, letter) => sum * 26 + letter.charCodeAt(0) - 64,
    0,
  );
  return { row: Number(found[2]) - 1, column: column - 1 };
}

export function linksOf(sheet: Sheet): SheetLink[] {
  return sheet.links.flatMap(({ ranges, to }) =>
    ranges.split(" ").flatMap((name) => {
      const range = rangeOf(name);
      return range ? [{ sheet: sheet.id, ...range, to }] : [];
    }),
  );
}

export function linkAt(links: readonly SheetLink[], sheet: string, row: number, column: number) {
  return links.find(
    (link) =>
      link.sheet === sheet &&
      row >= link.row &&
      row <= link.endRow &&
      column >= link.column &&
      column <= link.endColumn,
  );
}

/** The links after a change of the lines or tabs of the workbook. */
export function moveLinks(links: readonly SheetLink[], change: Change): readonly SheetLink[] {
  if (change.kind === "removeSheet") return links.filter((link) => link.sheet !== change.sheet);
  if (change.kind !== "rows" && change.kind !== "columns") return links;
  const [start, end] =
    change.kind === "rows" ? (["row", "endRow"] as const) : (["column", "endColumn"] as const);
  return links.flatMap((link) => {
    if (link.sheet !== change.sheet) return link;
    const first = moveLine(link[start], change.at, change.count);
    const last = moveLine(link[end], change.at, change.count);
    if (first === null && last === null) return [];
    return { ...link, [start]: first ?? change.at, [end]: last ?? change.at - 1 };
  });
}

/** The sheet and range inside the workbook that a link names. */
export function placeIn(location: string): { sheet: string; range: Range | null } {
  const split = location.lastIndexOf("!");
  const name = location.slice(0, Math.max(split, 0));
  return {
    sheet: name.replace(/^'(.*)'$/, "$1").replaceAll("''", "'"),
    range: rangeOf(location.slice(split + 1)),
  };
}
