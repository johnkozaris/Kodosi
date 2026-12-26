import { button, hint, make } from "../dom";

interface InlineHooks {
  onLink(url: string): void;
}

const TOKEN =
  /(\*\*[^*\n]+?\*\*|~~[^~\n]+?~~|`[^`\n]+`|\*[^*\n]+?\*|\[[^\]]+\]\(https?:\/\/[^\s)]+\)|https?:\/\/[^\s<>()]+)/g;

const MARKS = [
  ["**", "strong", ""],
  ["~~", "del", ""],
  ["`", "code", "md-code"],
  ["*", "em", ""],
] as const;

/** A part of a written line, and what shows of it. */
interface Piece {
  readonly from: number;
  readonly to: number;
  readonly shows: string;
  /** Where in the line the first letter that shows stands. */
  readonly inner: number;
  readonly mark?: (typeof MARKS)[number];
  readonly url?: string;
}

function pieces(text: string): Piece[] {
  const found: Piece[] = [];
  let last = 0;
  const plain = (to: number) => {
    if (to > last) found.push({ from: last, to, shows: text.slice(last, to), inner: last });
  };
  for (const { 0: raw, index: from } of text.matchAll(TOKEN)) {
    plain(from);
    const to = from + raw.length;
    const mark = MARKS.find(([sign]) => raw.startsWith(sign));
    const label = raw.startsWith("[") ? raw.indexOf("](") : -1;
    if (mark) {
      const [{ length }] = mark;
      found.push({ from, to, shows: raw.slice(length, -length), inner: from + length, mark });
    } else if (label < 0) found.push({ from, to, shows: raw, inner: from, url: raw });
    else {
      const url = raw.slice(label + 2, -1);
      found.push({ from, to, shows: raw.slice(1, label), inner: from + 1, url });
    }
    last = to;
  }
  plain(text.length);
  return found;
}

/** What a written line shows: its words, without marks and addresses. */
export function shown(text: string): string {
  return pieces(text)
    .map(({ shows }) => shows)
    .join("");
}

/** Where a letter that shows stands in the written line. At the edge of marked words, that is outside of their marks. */
export function written(text: string, letter: number): number {
  let left = letter;
  for (const { from, to, shows, inner } of pieces(text)) {
    if (left < shows.length) return left ? inner + left : from;
    left -= shows.length;
    if (!left) return to;
  }
  return text.length;
}

/** The written line after somebody typed into what shows of it. Marks stay around the words that are left between them. */
export function retyped(text: string, now: string): string {
  const before = shown(text);
  const most = Math.min(before.length, now.length);
  let head = 0;
  while (head < most && before[head] === now[head]) head++;
  let tail = 0;
  while (tail < most - head && before.at(-1 - tail) === now.at(-1 - tail)) tail++;
  const until = before.length - tail;
  let added = now.slice(head, now.length - tail);
  let at = 0;
  let line = "";
  for (const { from, to, shows, inner } of pieces(text)) {
    const kept = [shows.slice(0, Math.max(0, head - at)), shows.slice(Math.max(0, until - at))];
    at += shows.length;
    const words = kept.join(head < at ? added : "");
    if (head < at) added = "";
    line += kept.some(Boolean)
      ? text.slice(from, inner) + words + text.slice(inner + shows.length, to)
      : words;
  }
  return line + added;
}

export function appendHighlighted(parent: Node, text: string, query: string): void {
  if (!query) {
    parent.appendChild(document.createTextNode(text));
    return;
  }
  const lower = text.toLowerCase();
  const needle = query.toLowerCase();
  let at = 0;
  while (at < text.length) {
    const found = lower.indexOf(needle, at);
    if (found < 0) {
      parent.appendChild(document.createTextNode(text.slice(at)));
      break;
    }
    if (found > at) parent.appendChild(document.createTextNode(text.slice(at, found)));
    const mark = document.createElement("mark");
    mark.className = "match";
    mark.textContent = text.slice(found, found + needle.length);
    parent.appendChild(mark);
    at = found + needle.length;
  }
}

export function renderInline(text: string, hooks: InlineHooks, query: string): DocumentFragment {
  const frag = document.createDocumentFragment();
  if (!text) {
    frag.appendChild(document.createElement("br"));
    return frag;
  }
  for (const { shows, mark, url } of pieces(text)) {
    const part = url ? linkTo(url, hooks) : mark && make(mark[1], mark[2]);
    appendHighlighted(part ?? frag, shows, query);
    if (part) frag.append(part);
  }
  return frag;
}

function linkTo(url: string, hooks: InlineHooks): HTMLElement {
  const link = button("md-link");
  hint(link, url);
  link.addEventListener("mousedown", (e) => e.preventDefault());
  link.addEventListener("click", (e) => {
    e.stopPropagation();
    hooks.onLink(url);
  });
  return link;
}
