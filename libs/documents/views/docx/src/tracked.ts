import type { Mark, Node as ProseNode } from "prosemirror-model";
import { type EditorState, TextSelection, type Transaction } from "prosemirror-state";
import type { Edit } from "./commands";
import { schema } from "./schema";

interface Range {
  from: number;
  to: number;
}

interface Words extends Range {
  mark: Mark;
}

const ENDS = ["inserted", "deleted"] as const;

/** The end of a paragraph that someone added or took away. */
interface End {
  pos: number;
  name: (typeof ENDS)[number];
}

function isChange({ type }: Mark): boolean {
  return type === schema.marks.insertion || type === schema.marks.deletion;
}

function endsOf(node: ProseNode, pos: number): End[] {
  return ENDS.filter((name) => node.attrs[name] != null).map((name) => ({ pos, name }));
}

/** The stretches of changed words in a paragraph, with what the editor does not know between them. */
function runsIn(block: ProseNode, start: number): Range[] {
  const runs: Range[] = [];
  let joins = -1;
  const add = (from: number, to: number) => {
    const last = runs.at(-1);
    if (last && joins === from) last.to = to;
    else runs.push({ from, to });
    joins = to;
  };
  block.forEach((node, offset) => {
    const from = start + offset;
    if (node.marks.some(isChange)) add(from, from + node.nodeSize);
    else if (node.type === schema.nodes.inlineOpaque && joins === from) joins += node.nodeSize;
  });
  const end = start + block.content.size;
  if (endsOf(block, start).length > 0) add(end, end);
  return runs;
}

export function changeNear(state: EditorState, forward: boolean): Range | undefined {
  const runs: Range[] = [];
  state.doc.descendants((node, position) => {
    if (!node.isTextblock) return true;
    runs.push(...runsIn(node, position + 1));
    return false;
  });
  const { from, to } = state.selection;
  return forward
    ? runs.find((run) => run.from > to || (run.from === to && run.to > to))
    : runs.findLast((run) => run.to < from || (run.to === from && run.from < from));
}

export function selectChange(forward: boolean): Edit {
  return (state) => {
    const run = changeNear(state, forward);
    if (!run) return null;
    const selection = TextSelection.create(state.doc, run.from, run.to);
    return state.tr.setSelection(selection).scrollIntoView();
  };
}

function changesIn(state: EditorState, { from, to }: Range): { words: Words[]; ends: End[] } {
  const words: Words[] = [];
  const ends: End[] = [];
  state.doc.nodesBetween(from, to, (node, position) => {
    if (node.isTextblock) {
      const end = position + 1 + node.content.size;
      if (from <= end && end <= to) ends.push(...endsOf(node, position));
      return true;
    }
    if (!node.isInline) return;
    for (const mark of node.marks.filter(isChange)) {
      const end = Math.min(position + node.nodeSize, to);
      words.push({ from: Math.max(position, from), to: end, mark });
    }
  });
  return { words, ends };
}

/** The selection, or the change at the caret. */
function chosen({ selection }: EditorState): Range | undefined {
  const { empty, $from, from } = selection;
  if (!empty) return selection;
  return runsIn($from.parent, $from.start()).find((run) => run.from <= from && from <= run.to);
}

export function hasChanges(doc: ProseNode): boolean {
  let found = false;
  doc.descendants((node, position) => {
    found ||= node.marks.some(isChange) || endsOf(node, position).length > 0;
    return !found;
  });
  return found;
}

export function canDecide(state: EditorState): boolean {
  const range = chosen(state);
  if (!range) return false;
  const { words, ends } = changesIn(state, range);
  return words.length > 0 || ends.length > 0;
}

function removeEnd(transaction: Transaction, pos: number, name: End["name"]): void {
  const node = transaction.doc.nodeAt(pos);
  if (!node) return;
  const end = pos + node.nodeSize;
  const alone = transaction.doc.resolve(pos).parent.childCount === 1;
  const next = transaction.doc.resolve(end).nodeAfter;
  const words = node.content.content.some(({ type }) => type !== schema.nodes.inlineOpaque);
  if (!words && !alone) {
    transaction.delete(pos, end);
  } else if (words && next?.type === schema.nodes.paragraph) {
    transaction.delete(pos, end).insert(pos + 1, node.content);
  } else {
    transaction.setNodeAttribute(pos, name, null);
  }
}

/** Takes the changes of others in, or takes them back: the chosen ones or all. */
export function decide(accept: boolean, all: boolean): Edit {
  return (state) => {
    const range = all ? { from: 0, to: state.doc.content.size } : chosen(state);
    if (!range) return null;
    const { words, ends } = changesIn(state, range);
    if (words.length === 0 && ends.length === 0) return null;
    const stays = ({ mark }: Words) => (mark.type === schema.marks.insertion) === accept;
    const endStays = ({ name }: End) => (name === "inserted") === accept;
    const transaction = state.tr;
    const now = (pos: number) => transaction.mapping.map(pos);
    for (const { from, to, mark } of words.filter(stays)) transaction.removeMark(from, to, mark);
    for (const { pos, name } of ends.filter(endStays)) {
      transaction.setNodeAttribute(pos, name, null);
    }
    for (const change of words.filter((change) => !stays(change)).reverse()) {
      transaction.delete(now(change.from), now(change.to));
    }
    for (const { pos, name } of ends.filter((end) => !endStays(end)).reverse()) {
      removeEnd(transaction, now(pos), name);
    }
    return transaction;
  };
}
