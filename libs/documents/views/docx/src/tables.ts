import type { Node as ProseNode } from "prosemirror-model";
import { type EditorState, TextSelection } from "prosemirror-state";
import type { Edit } from "./commands";
import { schema } from "./schema";

const { table, tableRow, tableCell, paragraph } = schema.nodes;

interface Cell {
  node: ProseNode;
  pos: number;
  start: number;
  span: number;
}

interface Row {
  node: ProseNode;
  pos: number;
  cells: Cell[];
}

interface Around {
  table: ProseNode;
  pos: number;
  rows: Row[];
  row: number;
  cell: Cell;
}

function cellDepth(state: EditorState): number {
  const { $from } = state.selection;
  for (let depth = $from.depth; depth > 0; depth--) {
    if ($from.node(depth).type === tableCell) return depth;
  }
  return 0;
}

export function inTable(state: EditorState): boolean {
  return cellDepth(state) > 0;
}

function around(state: EditorState): Around | null {
  const depth = cellDepth(state);
  if (depth === 0) return null;
  const { $from } = state.selection;
  const around = $from.node(depth - 2);
  const pos = $from.before(depth - 2);
  const rows: Row[] = [];
  around.forEach((row, rowOffset) => {
    const rowPos = pos + 1 + rowOffset;
    const cells: Cell[] = [];
    let start = 0;
    row.forEach((cell, cellOffset) => {
      const span = Math.max(1, Number(cell.attrs.span) || 1);
      cells.push({ node: cell, pos: rowPos + 1 + cellOffset, start, span });
      start += span;
    });
    rows.push({ node: row, pos: rowPos, cells });
  });
  const row = $from.index(depth - 2);
  const cell = rows[row]?.cells[$from.index(depth - 1)];
  return cell ? { table: around, pos, rows, row, cell } : null;
}

function cellAt(row: Row | undefined, start: number): Cell | undefined {
  return row?.cells.find((cell) => cell.start === start);
}

function merged(cell: Cell | undefined): boolean {
  return cell?.node.attrs.merged === true;
}

function cellLike(like: Cell, span: number, inMerge: boolean): ProseNode {
  const first = like.node.firstChild;
  let look = null;
  if (first?.type === paragraph) {
    const { style, align, line, indent } = first.attrs;
    look = { style, align, line, indent };
  }
  const attrs = { props: like.node.attrs.props, span, merged: inMerge };
  return tableCell.create(attrs, paragraph.create(look));
}

export function rowAdded(below: boolean): Edit {
  return (state) => {
    const at = around(state);
    const row = at?.rows[at.row];
    if (!at || !row) return null;
    const next = at.rows[at.row + 1];
    const cells = row.cells.map((cell) =>
      cellLike(cell, cell.span, merged(below ? cellAt(next, cell.start) : cell)),
    );
    const added = tableRow.create(row.node.attrs, cells);
    return state.tr.insert(below ? row.pos + row.node.nodeSize : row.pos, added);
  };
}

export function columnAdded(right: boolean): Edit {
  return (state) => {
    const at = around(state);
    if (!at) return null;
    const column = right ? at.cell.start + at.cell.span : at.cell.start;
    const transaction = state.tr;
    for (const row of at.rows.toReversed()) {
      const across = row.cells.find(({ start, span }) => start < column && column < start + span);
      if (across) {
        transaction.setNodeAttribute(across.pos, "span", across.span + 1);
        continue;
      }
      const after = row.cells.find((cell) => cell.start >= column);
      const like = right ? (row.cells.findLast((cell) => cell.start < column) ?? after) : after;
      transaction.insert(
        after ? after.pos : row.pos + row.node.nodeSize - 1,
        cellLike(like ?? row.cells.at(-1) ?? at.cell, 1, false),
      );
    }
    return transaction;
  };
}

export const rowRemoved: Edit = (state) => {
  const at = around(state);
  const row = at?.rows[at.row];
  if (!at || !row) return null;
  if (at.rows.length === 1) return tableRemoved(state);
  const next = at.rows[at.row + 1];
  const transaction = state.tr;
  for (const cell of row.cells.toReversed()) {
    const below = cellAt(next, cell.start);
    if (merged(cell) || !below || !merged(below)) continue;
    const starts = tableCell.create({ ...below.node.attrs, merged: false }, cell.node.content);
    transaction.replaceWith(below.pos, below.pos + below.node.nodeSize, starts);
  }
  return transaction.delete(row.pos, row.pos + row.node.nodeSize);
};

export const columnRemoved: Edit = (state) => {
  const at = around(state);
  if (!at) return null;
  const from = at.cell.start;
  const to = at.cell.start + at.cell.span;
  const emptied = at.rows.map((row) =>
    row.cells.every((cell) => cell.start >= from && cell.start + cell.span <= to),
  );
  if (emptied.every(Boolean)) return tableRemoved(state);
  const transaction = state.tr;
  for (const [index, row] of [...at.rows.entries()].reverse()) {
    if (emptied[index]) {
      transaction.delete(row.pos, row.pos + row.node.nodeSize);
      continue;
    }
    for (const cell of row.cells.toReversed()) {
      const shared = Math.min(cell.start + cell.span, to) - Math.max(cell.start, from);
      if (shared <= 0) continue;
      if (shared >= cell.span) transaction.delete(cell.pos, cell.pos + cell.node.nodeSize);
      else transaction.setNodeAttribute(cell.pos, "span", cell.span - shared);
    }
  }
  return transaction;
};

export const tableRemoved: Edit = (state) => {
  const at = around(state);
  if (!at) return null;
  const transaction = state.tr;
  const end = at.pos + at.table.nodeSize;
  if (state.doc.resolve(at.pos).parent.childCount === 1) {
    transaction.replaceWith(at.pos, end, paragraph.create());
  } else {
    transaction.delete(at.pos, end);
  }
  return transaction.setSelection(TextSelection.near(transaction.doc.resolve(at.pos)));
};

export function tableInserted(columns: number, rows: number): Edit {
  return (state) => {
    if (!(state.selection instanceof TextSelection)) return null;
    const transaction = state.tr.deleteSelection();
    const { $from } = transaction.selection;
    if (!$from.parent.isTextblock) return null;
    let at = $from.after();
    if ($from.parentOffset === 0) {
      at = $from.before();
    } else if ($from.parentOffset < $from.parent.content.size) {
      transaction.split($from.pos);
      at = $from.pos + 1;
    }
    const cell = () => tableCell.create(null, paragraph.create());
    const row = () => tableRow.create(null, Array.from({ length: columns }, cell));
    const added = table.create(null, Array.from({ length: rows }, row));
    const next = transaction.doc.resolve(at).nodeAfter;
    transaction.insert(at, next?.type === paragraph ? added : [added, paragraph.create()]);
    return transaction.setSelection(TextSelection.create(transaction.doc, at + 4));
  };
}
