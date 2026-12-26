import { shown } from "./inline";

export type LineKind =
  | "text"
  | "h1"
  | "h2"
  | "h3"
  | "ul"
  | "ol"
  | "open"
  | "done"
  | "quote"
  | "hr"
  | "code"
  | "table"
  | "ink"
  | "file"
  | "space";

export interface Line {
  readonly kind: LineKind;
  readonly text: string;
  readonly indent?: number;
  readonly ordinal?: number;
  readonly lang?: string;
}

export interface Place {
  readonly line: number;
  readonly at: number;
  /** Which cell of a table it is in, or -1 for the language of some code. */
  readonly cell?: number;
}

export interface Change {
  readonly lines: readonly Line[];
  readonly caret: Place;
}

const OPEN = "[ ] ";
const DONE = "[x] ";
/** An empty line that is as tall as the ink that hangs into it. The notebook puts it above an answer. */
const SPACE = "![](space:)";
const DRAWING = /^!\[\]\(ink:([A-Za-z0-9-]+)\)$/;
const ATTACHMENT = /^!\[\]\(file:([A-Za-z0-9-]+)\)$/;
const TASK = /^(?:[-*] )?\[([ xX]?)\] /;
const TYPED_OL = /^(\d+)\. /;
const TABLE_ROW = /^\s*\|.+\|\s*$/;
export const TABLE_RULE = /^\s*\|(?:\s*:?-{2,}:?\s*\|)+\s*$/;
const HR_LINE = /^(?:---+|\*\*\*+|___+)$/;
const FENCE_LINE = /^```(.*)$/;
const MAX_INDENT = 4;
const MARKS: readonly (readonly [LineKind, string])[] = [
  ["h3", "### "],
  ["h2", "## "],
  ["h1", "# "],
  ["quote", "> "],
];

export const BLANK: Line = { kind: "text", text: "" };

function leadIndent(raw: string): { indent: number; rest: string } {
  const rest = raw.replace(/^[ \t]+/, "");
  const lead = raw.slice(0, raw.length - rest.length).replaceAll("\t", "  ");
  return { indent: Math.min(MAX_INDENT, Math.floor(lead.length / 2)), rest };
}

function withIndent({ indent: _, ...line }: Line, indent: number): Line {
  return indent ? { ...line, indent } : line;
}

// Typing accepts shortcuts like "[] " without rewriting them in existing notes.
function prefixed(raw: string, tasks: boolean, typing: boolean): Line | undefined {
  if (tasks) {
    const { indent, rest } = typing ? { indent: 0, rest: raw } : leadIndent(raw);
    const task = TASK.exec(rest);
    if (task && (typing || task[1])) {
      const kind = task[1]?.toLowerCase() === "x" ? "done" : "open";
      return withIndent({ kind, text: rest.slice(task[0].length) }, indent);
    }
    if (rest.startsWith("- ") || rest.startsWith("* ")) {
      return withIndent({ kind: "ul", text: rest.slice(2) }, indent);
    }
    const ol = TYPED_OL.exec(rest);
    if (ol?.[1]) {
      const ordinal = Math.max(1, Number.parseInt(ol[1], 10));
      return withIndent({ kind: "ol", text: rest.slice(ol[0].length), ordinal }, indent);
    }
  }
  const marked = MARKS.find(([, mark]) => raw.startsWith(mark));
  return marked && { kind: marked[0], text: raw.slice(marked[1].length) };
}

function parseSingleLine(raw: string, tasks: boolean): Line {
  const drawing = DRAWING.exec(raw);
  if (drawing?.[1]) return { kind: "ink", text: drawing[1] };
  const file = ATTACHMENT.exec(raw);
  if (file?.[1]) return { kind: "file", text: file[1] };
  if (raw === SPACE) return { kind: "space", text: "" };
  if (HR_LINE.test(raw.trim())) return { kind: "hr", text: "" };
  if (TABLE_ROW.test(raw)) return { kind: "table", text: raw.trim() };
  return prefixed(raw, tasks, false) ?? { kind: "text", text: raw };
}

function printSingleLine(line: Line): string {
  const pad = line.indent ? "  ".repeat(line.indent) : "";
  switch (line.kind) {
    case "open":
      return pad + OPEN + line.text;
    case "done":
      return pad + DONE + line.text;
    case "ul":
      return `${pad}- ${line.text}`;
    case "ol":
      return `${pad}${line.ordinal ?? 1}. ${line.text}`;
    case "hr":
      return "---";
    case "space":
      return SPACE;
    case "ink":
      return `![](ink:${line.text})`;
    case "file":
      return `![](file:${line.text})`;
    case "code":
      return `\`\`\`${line.lang ?? ""}\n${line.text}\n\`\`\``;
    default:
      return (MARKS.find(([kind]) => kind === line.kind)?.[1] ?? "") + line.text;
  }
}

export function parse(text: string, tasks = true): Line[] {
  const rows = text.split("\n");
  const lines: Line[] = [];
  for (let at = 0; at < rows.length; at++) {
    const fence = FENCE_LINE.exec(rows[at]!);
    let end = at + 1;
    while (fence && end < rows.length && rows[end]!.trim() !== "```") end++;
    if (fence && end < rows.length) {
      const lang = fence[1]!.trim();
      const code = rows.slice(at + 1, end).join("\n");
      lines.push({ kind: "code", text: code, ...(lang && { lang }) });
      at = end;
    } else lines.push(parseSingleLine(rows[at]!, tasks));
  }
  return lines;
}

export function print(lines: readonly Line[]): string {
  return lines.map(printSingleLine).join("\n");
}

export function isNonEditableBlock(line: Line | undefined): boolean {
  const kind = line?.kind;
  return kind === "ink" || kind === "file" || kind === "hr" || kind === "space";
}

export function isTextLine(line: Line): boolean {
  return !isNonEditableBlock(line) && line.kind !== "code" && line.kind !== "table";
}

export function isListKind(kind: LineKind): boolean {
  return kind === "open" || kind === "done" || kind === "ul" || kind === "ol";
}

/** What a line becomes by the marks that a person types at its start. */
export function typed(line: Line, tasks = true): Line {
  if (line.kind === "ul") {
    // The dash made a bullet of it before the brackets of a task came.
    const task = prefixed(`- ${line.text}`, tasks, true);
    return !task || task.kind === "ul" ? line : withIndent(task, line.indent ?? 0);
  }
  if (line.kind !== "text") return line;
  if (line.text === "---") return { kind: "hr", text: "" };
  if (line.text.startsWith("```") && line.text.endsWith(" ") && line.text.length >= 4) {
    const lang = line.text.slice(3).trim();
    return { kind: "code", text: "", ...(lang && { lang }) };
  }
  return prefixed(line.text, tasks, true) ?? line;
}

function at(lines: readonly Line[], index: number): Line {
  return lines[index] ?? BLANK;
}

/** The line that Enter begins beside this one, with the words that go there. Below it a number counts on. */
export function continued(line: Line, text: string, counts = 1): Line {
  if (line.kind === "ol") return { ...line, text, ordinal: (line.ordinal ?? 1) + counts };
  if (isListKind(line.kind) || (line.kind === "quote" && text))
    return { ...line, kind: line.kind === "done" ? "open" : line.kind, text };
  return { kind: "text", text };
}

export function split(lines: readonly Line[], caret: Place): Change {
  const line = at(lines, caret.line);
  if (!isTextLine(line)) {
    return {
      lines: lines.toSpliced(caret.line + 1, 0, BLANK),
      caret: { line: caret.line + 1, at: 0 },
    };
  }
  if ((isListKind(line.kind) || line.kind === "quote") && line.text === "") {
    const next = line.indent ? withIndent(line, line.indent - 1) : BLANK;
    return { lines: lines.with(caret.line, next), caret: { line: caret.line, at: 0 } };
  }
  // Return ends the mark of some code as a space does.
  const code = typed({ ...line, text: `${line.text} ` });
  if (code.kind === "code" && caret.at === line.text.length)
    return { lines: lines.with(caret.line, code), caret: { line: caret.line, at: 0 } };
  const before = caret.at === 0 && line.text !== "";
  const rows = before
    ? [continued(line, "", 0), line]
    : [{ ...line, text: line.text.slice(0, caret.at) }, continued(line, line.text.slice(caret.at))];
  return {
    lines: lines.toSpliced(caret.line, 1, ...rows),
    caret: { line: caret.line + 1, at: 0 },
  };
}

export function indentLine(
  lines: readonly Line[],
  index: number,
  delta: 1 | -1,
): Change | undefined {
  const line = at(lines, index);
  if (!isListKind(line.kind)) return undefined;
  const current = line.indent ?? 0;
  const next = Math.max(0, Math.min(MAX_INDENT, current + delta));
  if (next === current) return undefined;
  return {
    lines: lines.with(index, withIndent(line, next)),
    caret: { line: index, at: line.text.length },
  };
}

export function joinBack(lines: readonly Line[], index: number): Change | undefined {
  const line = at(lines, index);
  if (!isTextLine(line)) return undefined;
  if (line.kind === "text") return joinForward(lines, index - 1);
  const updated = line.indent
    ? withIndent(line, line.indent - 1)
    : { kind: "text" as const, text: line.text };
  return { lines: lines.with(index, updated), caret: { line: index, at: 0 } };
}

export function joinForward(lines: readonly Line[], index: number): Change | undefined {
  const line = lines[index];
  const next = lines[index + 1];
  if (!line || !next || !isTextLine(line) || !isTextLine(next)) return undefined;
  return {
    lines: lines.toSpliced(index, 2, { ...line, text: line.text + next.text }),
    caret: { line: index, at: line.text.length },
  };
}

function ordered(one: Place, other: Place): [Place, Place] {
  const first = one.line < other.line || (one.line === other.line && one.at <= other.at);
  return first ? [one, other] : [other, one];
}

export function ended(lines: readonly Line[], from: Place, to: Place): Place {
  if (to.at !== 0 || to.line <= from.line) return to;
  const before = at(lines, to.line - 1);
  return { line: to.line - 1, at: isNonEditableBlock(before) ? 0 : before.text.length };
}

export function cut(lines: readonly Line[], one: Place, other: Place): Change {
  const [from, to] = ordered(one, other);
  const first = at(lines, from.line);
  const last = at(lines, to.line);
  const head = isNonEditableBlock(first) ? "" : first.text.slice(0, from.at);
  const tail = isNonEditableBlock(last) ? "" : last.text.slice(to.at);
  const merged: Line = !isTextLine(first)
    ? { kind: "text", text: head + tail }
    : { ...first, text: head + tail };
  return {
    lines: lines.toSpliced(from.line, to.line - from.line + 1, merged),
    caret: { line: from.line, at: head.length },
  };
}

export function insert(lines: readonly Line[], caret: Place, text: string, tasks = true): Change {
  const line = at(lines, caret.line);
  if (!isTextLine(line)) {
    const below = split(lines, caret);
    return insert(below.lines, below.caret, text, tasks);
  }
  const normalized = text.replace(/\r\n?/g, "\n");
  const head = line.text.slice(0, caret.at);
  const tail = line.text.slice(caret.at);
  const firstBreak = normalized.indexOf("\n");
  if (firstBreak < 0) {
    const merged = { ...line, text: head + normalized + tail };
    const next = head ? merged : typed(merged, tasks);
    return {
      lines: lines.with(caret.line, next),
      caret: { line: caret.line, at: Math.max(0, next.text.length - tail.length) },
    };
  }

  const put = parse(normalized, tasks);
  if (isTextLine(put[0]!)) {
    if (head || (tail && line.kind !== "text")) {
      put[0] = { ...line, text: head + normalized.slice(0, firstBreak) };
    }
  } else if (head) {
    put.unshift({ ...line, text: head });
  } else if (joins(lines[caret.line - 1], put)) {
    put.unshift(BLANK);
  }
  // Blocks use their own text as an identifier or markup. Go on in a line of its own.
  if (!isTextLine(put.at(-1)!)) put.push(tail ? { ...line, text: "" } : BLANK);
  const last = put.length - 1;
  const end = put[last]!;
  if (tail) put[last] = { ...end, text: end.text + tail };
  return {
    lines: lines.slice(0, caret.line).concat(put, lines.slice(caret.line + 1)),
    caret: { line: caret.line + last, at: isTextLine(end) ? end.text.length : 0 },
  };
}

// Tables that touch are read back as one, with the second header and its rule among the rows.
function joins(above: Line | undefined, put: readonly Line[]): boolean {
  return above?.kind === "table" && put[0]?.kind === "table" && TABLE_RULE.test(put[1]?.text ?? "");
}

export function insertBlock(lines: readonly Line[], index: number, ...blocks: Line[]): Change {
  const current = at(lines, index);
  const empty = current.kind === "text" && !current.text.trim();
  const start = empty ? index : index + 1;
  const put = joins(lines[start - 1], blocks) ? [BLANK, ...blocks] : blocks;
  return {
    lines: lines.toSpliced(start, empty ? 1 : 0, ...put, BLANK),
    caret: { line: start + put.length, at: 0 },
  };
}

export function toggled(lines: readonly Line[], index: number): Line[] {
  const line = at(lines, index);
  if (!isTextLine(line)) return [...lines];
  return lines.with(index, {
    kind: line.kind === "open" ? "done" : "open",
    text: line.text,
    ...(line.indent ? { indent: line.indent } : {}),
  });
}

export function setLineKind(
  lines: readonly Line[],
  index: number,
  kind: LineKind,
  tasks = true,
): Change {
  if (kind === "hr") return insertBlock(lines, index, { kind, text: "" });
  const line = at(lines, index);
  if (line.kind === "code" && kind === "code") {
    const put = parse(line.text, tasks);
    const last = put.at(-1)!;
    return {
      lines: lines.toSpliced(index, 1, ...put),
      caret: { line: index + put.length - 1, at: isTextLine(last) ? last.text.length : 0 },
    };
  }
  const caret = { line: index, at: line.text.length };
  if (!isTextLine(line)) return { lines, caret };
  const next = line.kind === kind ? "text" : kind;
  const styled: Line = { kind: next, text: line.text, ...(next === "ol" && { ordinal: 1 }) };
  return { lines: lines.with(index, styled), caret };
}

export function nearest(
  lines: readonly Line[],
  fits: (line: Line) => boolean,
  from: number,
): number {
  let found = -1;
  lines.forEach((line, index) => {
    if (!fits(line)) return;
    if (found < 0 || Math.abs(index - from) < Math.abs(found - from)) found = index;
  });
  return found;
}

export function words(lines: readonly Line[], from: Place, to: Place): string {
  const [start, end] = ordered(from, to);
  return lines
    .slice(start.line, end.line + 1)
    .map((line, index, all) => {
      if (isNonEditableBlock(line)) return "";
      const head = index === 0 ? start.at : 0;
      const tail = index === all.length - 1 ? end.at : line.text.length;
      return line.text.slice(head, tail);
    })
    .join("\n");
}

interface Block {
  readonly name: number;
  readonly text: string;
}

export function blocks(lines: readonly Line[]): Block[] {
  const found: Block[] = [];
  let start = -1;
  const close = (end: number) => {
    if (start < 0) return;
    const body = lines.slice(start + 1, end).map((line) => line.text);
    found.push({ name: start, text: (body.length ? body : [at(lines, start).text]).join("\n") });
    start = -1;
  };
  lines.forEach((line, index) => {
    if (isNonEditableBlock(line) || line.text.trim() === "") close(index);
    else if (start < 0) start = index;
  });
  close(lines.length);
  return found;
}

export function parseImportedMarkdown(
  filename: string,
  rawText: string,
): { title: string; body: string } {
  let content = rawText.replace(/\r\n?/g, "\n");
  if (content.startsWith("---\n")) {
    const end = content.indexOf("\n---\n", 4);
    if (end > 0) content = content.slice(end + 5);
  }
  const lines = content.split("\n");
  const written = (from: number) => lines.findIndex((line, at) => at >= from && line.trim() !== "");
  const first = written(0);
  const heading = lines[first]?.startsWith("# ") ? lines[first].slice(2).trim() : undefined;
  const start = heading === undefined ? first : written(first + 1);
  return {
    title: heading ?? filename.replace(/\.(md|markdown|txt)$/i, "").trim(),
    body: start < 0 ? "" : lines.slice(start).join("\n").trimEnd(),
  };
}

export function countWords(lines: readonly Line[]): { words: number; chars: number } {
  let [words, chars] = [0, 0];
  for (const line of lines) {
    const written = isNonEditableBlock(line) ? "" : line.text.trim();
    if (!written) continue;
    words += written.split(/\s+/).length;
    chars += line.text.length;
  }
  return { words, chars };
}

const PLAIN_MARKS: Partial<Record<LineKind, string>> = { ul: "• ", open: "☐ ", done: "☑ " };

/** The words with each file as `name` calls it, and no drawings: their numbers say nothing outside of the notebook. */
export function nameFiles(text: string, name: (id: string) => string | undefined): string {
  const lines = text.split("\n").flatMap((raw) => {
    if (DRAWING.test(raw)) return [];
    if (raw === SPACE) return "";
    const id = ATTACHMENT.exec(raw)?.[1];
    return id ? (name(id) ?? []) : raw;
  });
  return lines.join("\n");
}

export function plainTextOf(text: string): string {
  return parse(text)
    .filter((line) => !isNonEditableBlock(line))
    .map(({ kind, ordinal = 1, text }) => {
      const mark = kind === "ol" ? `${ordinal}. ` : (PLAIN_MARKS[kind] ?? "");
      return mark + shown(text).trim();
    })
    .join("\n")
    .trim();
}
