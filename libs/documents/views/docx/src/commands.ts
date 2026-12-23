import type { Mark, Node as ProseNode } from "prosemirror-model";
import { type EditorState, TextSelection, type Transaction } from "prosemirror-state";
import { schema } from "./schema";
import type { DocxView, StyleLook } from "./styles";
import { inTable } from "./tables";

/** A change of the text, or null where it does not fit. */
export type Edit = (state: EditorState) => Transaction | null;

export type Align = "left" | "center" | "right" | "both";
export type MarkName = "bold" | "italic" | "underline" | "strike" | "superscript" | "subscript";

interface TextLook {
  color?: string | null;
  size?: string | null;
  font?: string | null;
  highlight?: string | null;
}

type Attrs = Record<string, unknown>;

const LOOK_MARKS = [
  "bold",
  "italic",
  "underline",
  "strike",
  "superscript",
  "subscript",
  "textStyle",
] as const;
const MOST_LEVEL = 8;
const INDENT_STEP = 720;
const PAGE = { width: 595, left: 72, right: 72 };
const EMAIL = /^[^\s@/:]+@[^\s@/]+\.[^\s@/]+$/;
const HOST = /^[^\s@/:]+\.[^\s@/:]+([:/?#]|$)/;

function marksAt(state: EditorState): readonly Mark[] {
  const { empty, from, to, $from } = state.selection;
  if (empty) return state.storedMarks ?? $from.marks();
  let found: readonly Mark[] | undefined;
  state.doc.nodesBetween(from, to, (node) => {
    if (!found && node.isText) found = node.marks;
    return !found;
  });
  return found ?? [];
}

export function textLook(state: EditorState): TextLook {
  return schema.marks.textStyle.isInSet(marksAt(state))?.attrs ?? {};
}

/** Whether all selected words have the mark, or what is typed next gets it. */
export function isMarked(state: EditorState, name: MarkName): boolean {
  const type = schema.marks[name];
  const { empty, from, to } = state.selection;
  if (empty) return type.isInSet(marksAt(state)) !== undefined;
  const words: boolean[] = [];
  state.doc.nodesBetween(from, to, (node) => {
    if (node.isText) words.push(type.isInSet(node.marks) !== undefined);
  });
  return words.length > 0 && words.every(Boolean);
}

export function toggleMark(name: MarkName): Edit {
  return (state) => {
    const type = schema.marks[name];
    const { empty, from, to } = state.selection;
    if (isMarked(state, name)) {
      return empty ? state.tr.removeStoredMark(type) : state.tr.removeMark(from, to, type);
    }
    const mark = type.create();
    return empty ? state.tr.addStoredMark(mark) : state.tr.addMark(from, to, mark);
  };
}

export function setTextLook(patch: TextLook): Edit {
  const type = schema.marks.textStyle;
  const changed = (marks: readonly Mark[]) => {
    const look = { ...type.isInSet(marks)?.attrs, ...patch };
    return Object.values(look).some((value) => value != null) ? type.create(look) : null;
  };
  return (state) => {
    const { empty, from, to } = state.selection;
    if (empty) {
      const mark = changed(marksAt(state));
      return mark ? state.tr.addStoredMark(mark) : state.tr.removeStoredMark(type);
    }
    const transaction = state.tr;
    state.doc.nodesBetween(from, to, (node, position) => {
      if (!node.isText) return;
      const start = Math.max(position, from);
      const end = Math.min(position + node.nodeSize, to);
      const mark = changed(node.marks);
      if (mark) transaction.addMark(start, end, mark);
      else transaction.removeMark(start, end, type);
    });
    return transaction;
  };
}

export const clearLook: Edit = (state) => {
  const { empty, from, to } = state.selection;
  const transaction = state.tr;
  for (const type of LOOK_MARKS.map((name) => schema.marks[name])) {
    if (empty) transaction.removeStoredMark(type);
    else transaction.removeMark(from, to, type);
  }
  return transaction;
};

export function paragraphAt(state: EditorState): ProseNode | null {
  const parent = state.selection.$from.parent;
  return parent.type === schema.nodes.paragraph ? parent : null;
}

/** Sets these attributes alone, so that others can set other ones of the same paragraph. */
function paragraphs(change: (paragraph: ProseNode) => Attrs | null): Edit {
  return (state) => {
    const { from, to } = state.selection;
    const transaction = state.tr;
    state.doc.nodesBetween(from, to, (node, position) => {
      if (node.type !== schema.nodes.paragraph) return true;
      for (const [name, value] of Object.entries(change(node) ?? {})) {
        if (node.attrs[name] !== value) transaction.setNodeAttribute(position, name, value);
      }
      return false;
    });
    return transaction;
  };
}

export function setStyle(style: string): Edit {
  return paragraphs(() => ({ style }));
}

export function setAlign(align: Align): Edit {
  return paragraphs(() => ({ align }));
}

export function setLine(line: string): Edit {
  return paragraphs(() => ({ line }));
}

export function lineOf(state: EditorState): string | null {
  return (paragraphAt(state)?.attrs.line as string | null | undefined) ?? null;
}

function styleOf(view: DocxView, paragraph: ProseNode | null): StyleLook | undefined {
  const styles = view.styles;
  const id = (paragraph?.attrs.style as string | null) ?? styles?.defaultParagraph;
  return id ? styles?.styles[id] : undefined;
}

export function alignOf(view: DocxView, paragraph: ProseNode | null): Align {
  const align = (paragraph?.attrs.align as string | null) ?? styleOf(view, paragraph)?.align;
  if (align === "center" || align === "right" || align === "both") return align;
  if (align === "end") return "right";
  if (align === "distribute") return "both";
  return "left";
}

export function sizeOf(view: DocxView, state: EditorState): number {
  const own = textLook(state).size;
  if (own) return Number(own) / 2;
  return styleOf(view, paragraphAt(state))?.size ?? view.styles?.defaults.size ?? 11;
}

export function fontOf(view: DocxView, state: EditorState): string {
  return (
    textLook(state).font ??
    styleOf(view, paragraphAt(state))?.font ??
    view.styles?.defaults.font ??
    "Calibri"
  );
}

export function listsOf(view: DocxView): { bullets: string | null; numbers: string | null } {
  const lists = Object.entries(view.numbering ?? {});
  const first = (bullets: boolean) =>
    lists.find(([, levels]) => {
      const format = levels[0]?.format;
      return bullets ? format === "bullet" : format !== undefined && format !== "bullet";
    })?.[0] ?? null;
  return { bullets: first(true), numbers: first(false) };
}

export function toggleList(list: string): Edit {
  return (state) => {
    const change =
      paragraphAt(state)?.attrs.numId === list
        ? () => ({ numId: null, ilvl: null })
        : ({ attrs }: ProseNode) => ({ numId: list, ilvl: attrs.ilvl ?? "0" });
    return paragraphs(change)(state);
  };
}

function inList(paragraph: ProseNode): boolean {
  const list = paragraph.attrs.numId as string | null | undefined;
  return Boolean(list) && list !== "0";
}

function levelled(paragraph: ProseNode, step: 1 | -1): Attrs | null {
  const level = Number(paragraph.attrs.ilvl ?? 0);
  const next = Math.min(MOST_LEVEL, Math.max(0, level + step));
  return next === level ? null : { ilvl: String(next) };
}

function indentOf(view: DocxView, paragraph: ProseNode): number {
  const own = paragraph.attrs.indent as string | null | undefined;
  if (own != null) return Number(own) || 0;
  return Math.round((styleOf(view, paragraph)?.indent ?? 0) * 20);
}

function mostIndent(view: DocxView): number {
  const page = view.page;
  const width =
    (page?.width ?? PAGE.width) - (page?.left ?? PAGE.left) - (page?.right ?? PAGE.right);
  return Math.round(width * 20) - INDENT_STEP;
}

function indented(view: DocxView, paragraph: ProseNode, step: 1 | -1): Attrs | null {
  if (inList(paragraph)) return levelled(paragraph, step);
  const now = indentOf(view, paragraph);
  if (step > 0) {
    const next = (Math.floor(now / INDENT_STEP) + 1) * INDENT_STEP;
    return next > mostIndent(view) ? null : { indent: String(next) };
  }
  if (now <= 0) return null;
  return { indent: String(Math.max(0, (Math.ceil(now / INDENT_STEP) - 1) * INDENT_STEP)) };
}

export function indent(view: DocxView, step: 1 | -1): Edit {
  return paragraphs((paragraph) => indented(view, paragraph, step));
}

export function canIndent(state: EditorState, view: DocxView, step: 1 | -1): boolean {
  const paragraph = paragraphAt(state);
  return paragraph !== null && indented(view, paragraph, step) !== null;
}

export function shiftLevel(step: 1 | -1): Edit {
  return paragraphs((paragraph) => (inList(paragraph) ? levelled(paragraph, step) : null));
}

/** A step deeper in a list, and a tab in other words. */
export const tab: Edit = (state) => {
  const paragraph = paragraphAt(state);
  if (paragraph && inList(paragraph)) return shiftLevel(1)(state);
  return state.tr.replaceSelectionWith(schema.nodes.tab.create()).scrollIntoView();
};

export function linkAddress(typed: string): string | null {
  const text = typed.trim();
  let address = text;
  if (!/^(https?|mailto):/i.test(text)) {
    if (EMAIL.test(text)) address = `mailto:${text}`;
    else if (HOST.test(text)) address = `https://${text}`;
    else return null;
  }
  if (!URL.canParse(address)) return null;
  const url = new URL(address);
  if (url.protocol === "mailto:") return url.pathname.includes("@") ? address : null;
  return url.hostname ? address : null;
}

/** The link that holds the selection. */
export function linkAt(state: EditorState): { from: number; to: number; href: string } | null {
  const { $from, from, to } = state.selection;
  const { parent, parentOffset } = $from;
  const type = schema.marks.link;
  const sides = [parent.childAfter(parentOffset), parent.childBefore(parentOffset)];
  const side = sides.find(({ node }) => node && type.isInSet(node.marks));
  const mark = side?.node && type.isInSet(side.node.marks);
  if (!side || !mark) return null;
  let [first, end] = [side.index, side.index + 1];
  while (first > 0 && mark.isInSet(parent.child(first - 1).marks)) first--;
  while (end < parent.childCount && mark.isInSet(parent.child(end).marks)) end++;
  const link = { from: $from.posAtIndex(first), to: $from.posAtIndex(end), href: mark.attrs.href };
  return link.from <= from && to <= link.to ? link : null;
}

export function linked(address: string, words: string): Edit {
  const type = schema.marks.link;
  const mark = type.create({ href: address });
  return (state) => {
    const link = linkAt(state);
    const { from, to, empty } = state.selection;
    const transaction = state.tr;
    // The same address again leaves the link with everything that the file says of it.
    if (link?.href === address) return null;
    if (link) return transaction.addMark(link.from, link.to, mark);
    if (!empty) return transaction.addMark(from, to, mark);
    const end = from + words.length;
    transaction.insertText(words, from).addMark(from, end, mark);
    const at = transaction.doc.resolve(end);
    return transaction
      .setSelection(new TextSelection(at))
      .setStoredMarks(type.removeFromSet(at.marks()));
  };
}

export const unlinked: Edit = (state) => {
  const link = linkAt(state);
  return link && state.tr.removeMark(link.from, link.to, schema.marks.link);
};

export const pageBroken: Edit = (state) => {
  if (inTable(state) || !(state.selection instanceof TextSelection)) return null;
  const transaction = state.tr.deleteSelection();
  const { pos, parent } = transaction.selection.$from;
  if (parent.type !== schema.nodes.paragraph) return null;
  transaction.insert(pos, schema.nodes.pageBreak.create());
  transaction.split(pos + 1, 1, [{ type: parent.type, attrs: { ...parent.attrs, id: null } }]);
  return transaction.setSelection(TextSelection.create(transaction.doc, pos + 3));
};
