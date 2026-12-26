import type { FileMeta } from "@notes/contract";
import { NEW_DRAWING } from "../ink/drawing";
import { sameSketch } from "../ink/ink";
import type { Sketch } from "../ink/pencil";
import type { Editor } from "./editor";
import type { InlineFormat, InsertAction } from "./formats";
import { BLANK, insertBlock, isTextLine, type Line, parse, setLineKind } from "./lines";
import { printTable } from "./table";

/** What an agent answered, with what it drew. */
interface Section {
  readonly by: string;
  readonly text: string;
  readonly sketch?: Sketch | undefined;
  readonly file?: { readonly id: string; readonly meta: FileMeta } | undefined;
}

const MARKS: Readonly<Record<InlineFormat, string>> = {
  bold: "**",
  italic: "*",
  strike: "~~",
  code: "`",
};

/** A line with marks around a part of it, or without those that it had, and where the caret goes. */
function marked(line: string, from: number, to: number, mark: string) {
  const { length } = mark;
  const [before, part, after] = [line.slice(0, from), line.slice(from, to), line.slice(to)];
  if (part.length >= length * 2 && part.startsWith(mark) && part.endsWith(mark)) {
    const inner = part.slice(length, -length);
    return { text: before + inner + after, at: from + inner.length };
  }
  if (before.endsWith(mark) && after.startsWith(mark))
    return { text: before.slice(0, -length) + part + after.slice(length), at: to - length };
  return { text: before + mark + part + mark + after, at: to + length * (part ? 2 : 1) };
}

function newId(): string {
  return crypto.randomUUID().slice(0, 8);
}

/** What a key, a menu or an agent puts on the page. Each time it is one step for undo. */
export class Inserts {
  private readonly editor: Editor;

  constructor(editor: Editor) {
    this.editor = editor;
  }

  /** Puts marks around the chosen words, or takes them away. */
  format(format: InlineFormat): void {
    const { editor } = this;
    const chosen = editor.writable && editor.caret.selected();
    if (!chosen) return;
    const { from, to } = chosen;
    const line = editor.lines[from.line];
    if (from.line !== to.line || !line || !isTextLine(line)) return;
    const { text, at } = marked(line.text, from.at, to.at, MARKS[format]);
    editor.apply({
      lines: editor.lines.with(from.line, { ...line, text }),
      caret: { line: from.line, at },
    });
  }

  /** Makes a block of the line at the caret, or puts one after it. `slashed`: a slash on it opened the menu. */
  block(action: InsertAction, slashed = false): void {
    const { editor } = this;
    if (!editor.writable) return;
    const caret = editor.caret.selected()?.to;
    const at = caret?.line ?? editor.caret.lineInHand() ?? Math.max(0, editor.lines.length - 1);
    const slash = slashed && editor.lines[at]?.text.startsWith("/");
    const lines = slash ? editor.lines.with(at, BLANK) : editor.lines;
    if (action === "ink") this.drawing(lines, at);
    else if (action === "table") this.table(lines, at);
    else if (action === "timestamp") this.stamp(lines, at, slash ? 0 : caret?.at);
    else if (action !== "file") this.kind(lines, at, action);
    else if (slash) editor.apply({ lines, caret: { line: at, at: 0 } });
  }

  private kind(
    lines: readonly Line[],
    at: number,
    kind: Exclude<InsertAction, "ink" | "table" | "timestamp" | "file">,
  ): void {
    const { editor } = this;
    const change = setLineKind(lines, at, kind, editor.tasks);
    if (change.lines === editor.lines) return;
    const code = change.lines[at]?.kind === "code";
    editor.apply(code ? { lines: change.lines } : change);
    if (code) editor.focusCode(at);
  }

  private table(base: readonly Line[], at: number): void {
    const cells = Array.from({ length: 3 }, () => ["", "", ""]);
    const rows = printTable(cells).map((text): Line => ({ kind: "table", text }));
    const { lines, caret } = insertBlock(base, at, ...rows);
    this.editor.apply({ lines });
    const table = this.editor.lineAt(caret.line - 1);
    requestAnimationFrame(() => table?.querySelector("th")?.focus());
  }

  private stamp(lines: readonly Line[], index: number, caret: number | undefined): void {
    const line = lines[index];
    if (!line || !isTextLine(line)) return;
    const now = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
    const stamp = now.format(new Date());
    const at = caret ?? line.text.length;
    const text = line.text.slice(0, at) + stamp + line.text.slice(at);
    this.editor.apply({
      lines: lines.with(index, { ...line, text }),
      caret: { line: index, at: at + stamp.length },
    });
  }

  private drawing(base: readonly Line[], at = base.length - 1, sketch?: Sketch): void {
    const { editor } = this;
    const id = newId();
    const { lines, caret } = insertBlock(base, at, { kind: "ink", text: id });
    const ink = {
      height: sketch?.height ?? NEW_DRAWING,
      strokes: [],
      ...(sketch && { sketch: sketch.paths }),
    };
    editor.apply({ lines, inks: { ...editor.inks, [id]: ink } });
    editor.lineAt(caret.line - 1)?.scrollIntoView({ block: "nearest" });
  }

  sketch(sketch: Sketch): void {
    const { editor } = this;
    if (editor.writable) this.drawing(editor.lines, editor.caret.lineInHand(), sketch);
  }

  /** The drawing at the caret, or else the one that shows. */
  get surface(): string | undefined {
    const { editor } = this;
    const line = editor.lines[editor.caret.current() ?? -1];
    if (line) return line.kind === "ink" ? line.text : undefined;
    const view = editor.scroller?.getBoundingClientRect();
    return view && editor.blocks.drawingIn(view);
  }

  /** Gives a drawing another sketch below its strokes, or none. */
  illustrate(id: string, sketch: Sketch | undefined): void {
    const { editor } = this;
    const ink = editor.inks[id];
    if (!editor.writable || !ink || editor.hand.busy) return;
    const height = Math.max(ink.height, sketch?.height ?? 0);
    if (height === ink.height && sameSketch(ink.sketch, sketch?.paths)) return;
    const { sketch: _old, ...paper } = ink;
    const next = sketch ? { ...paper, height, sketch: sketch.paths } : paper;
    editor.apply({ lines: editor.lines, inks: { ...editor.inks, [id]: next } });
  }

  /** Puts a file at the caret, or in place of the empty drawing that it was meant for. */
  file(id: string, meta: FileMeta, surface?: string): void {
    const { editor } = this;
    if (!editor.writable) return;
    const at = surface
      ? editor.lines.findIndex((line) => line.kind === "ink" && line.text === surface)
      : (editor.caret.lineInHand() ?? editor.lines.length - 1);
    if (at < 0) return;
    const file: Line = { kind: "file", text: id };
    const drawing = surface && editor.inks[surface];
    const blank = drawing && !drawing.strokes.length && !drawing.sketch;
    const { lines, caret } = blank
      ? { lines: editor.lines.with(at, file), caret: { line: at + 1 } }
      : insertBlock(editor.lines, at, file);
    editor.apply({
      lines,
      caret: { line: Math.min(caret.line, lines.length - 1), at: 0 },
      files: { ...editor.files, [id]: meta },
    });
  }

  /** The lines of the page, with empty ones as far down as its handwriting goes. */
  cleared(): readonly Line[] {
    const { lines, root, writing } = this.editor;
    const covered = writing.bottomPx - root.offsetHeight;
    if (covered <= 0) return lines;
    const lineHeight = Number.parseFloat(getComputedStyle(root).lineHeight);
    return [...lines, ...Array<Line>(Math.ceil(covered / lineHeight)).fill(BLANK)];
  }

  /** Adds an answer below all that is on the page, also the handwriting. */
  answer({ by, text, sketch, file }: Section): void {
    const { editor } = this;
    if (!editor.writable || editor.hand.busy) return;
    const written =
      editor.writing.bottomPx || editor.lines.some((line) => !isTextLine(line) || line.text.trim());
    const lines: Line[] = written ? [...this.cleared(), BLANK, { kind: "hr", text: "" }] : [];
    const start = lines.length;
    lines.push({ kind: "h3", text: by }, ...(text ? parse(text, editor.tasks) : []));
    let { inks, files } = editor;
    if (sketch) {
      const id = newId();
      const height = Math.max(sketch.height, NEW_DRAWING);
      lines.push({ kind: "ink", text: id });
      inks = { ...inks, [id]: { height, strokes: [], sketch: sketch.paths } };
    }
    if (file) {
      lines.push({ kind: "file", text: file.id });
      files = { ...files, [file.id]: file.meta };
    }
    editor.apply({ lines: [...lines, BLANK], inks, files });
    editor.lineAt(start)?.scrollIntoView({ block: "nearest" });
  }
}
