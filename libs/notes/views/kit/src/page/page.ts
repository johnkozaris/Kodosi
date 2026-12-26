import type { FileMeta, Ink } from "@notes/contract";
import { sameFiles } from "../book/changes";
import { PAGE, sameInk, sameInks, sameSketch } from "../ink/ink";
import { BLANK, type Line } from "./lines";

export type Inks = Readonly<Record<string, Ink>>;
type Files = Readonly<Record<string, FileMeta>>;

export interface Page {
  readonly lines: readonly Line[];
  readonly inks: Inks;
  readonly files: Files;
}

export function sameLine(one: Line, other: Line | undefined): boolean {
  return (
    one === other ||
    (one.kind === other?.kind &&
      one.text === other.text &&
      one.indent === other.indent &&
      one.ordinal === other.ordinal &&
      one.lang === other.lang)
  );
}

export function alike(one: Page, other: Page): boolean {
  return (
    one.lines.length === other.lines.length &&
    one.lines.every((line, at) => sameLine(line, other.lines[at])) &&
    sameInks(one.inks, other.inks) &&
    sameFiles(one.files, other.files)
  );
}

/** Whether one of two pages is the other with an answer below it. */
export function answered(one: Page, other: Page): boolean {
  const [less, more] = one.lines.length < other.lines.length ? [one, other] : [other, one];
  const same = ([id, ink]: [string, Ink]) => {
    const there = more.inks[id];
    return !!there && sameInk(ink, there);
  };
  return (
    more.lines[less.lines.length]?.kind === "space" &&
    less.lines.every((line, at) => sameLine(line, more.lines[at])) &&
    Object.entries(less.inks).every(same) &&
    Object.keys(less.files).every((id) => id in more.files)
  );
}

export function drawingId(line: Line): string | undefined {
  if (line.kind === "file") return `file:${line.text}`;
  return line.kind === "ink" ? line.text : undefined;
}

export function unchanged(before: Page, after: Page, id: string): boolean {
  const shown = (page: Page) =>
    id === PAGE ? !!page.inks[PAGE] : page.lines.some((line) => drawingId(line) === id);
  if (shown(before) !== shown(after)) return false;
  const [was, is] = [before.inks[id], after.inks[id]];
  return (
    !shown(after) ||
    was === is ||
    (was !== undefined &&
      is !== undefined &&
      was.height === is.height &&
      sameSketch(was.sketch, is.sketch) &&
      was.strokes.length === is.strokes.length &&
      was.strokes.every((stroke, at) => stroke === is.strokes[at]))
  );
}

function referenced<T>(entries: Readonly<Record<string, T>>, shown: ReadonlySet<string>) {
  if (Object.keys(entries).every((id) => shown.has(id))) return entries;
  return Object.fromEntries(Object.entries(entries).filter(([id]) => shown.has(id)));
}

export function canonicalPage(lines: readonly Line[], inks: Inks, files: Files): Page {
  const safeLines = lines.length ? lines : [BLANK];
  if (!Object.keys(inks).length && !Object.keys(files).length)
    return { lines: safeLines, inks, files };
  const shownInk = new Set<string>();
  const shownFiles = new Set<string>();
  if (inks[PAGE]?.paper || inks[PAGE]?.strokes.length) shownInk.add(PAGE);
  for (const line of lines) {
    if (line.kind === "file") shownFiles.add(line.text);
    const id = drawingId(line);
    if (id && (line.kind === "ink" || (files[line.text] && inks[id]?.strokes.length)))
      shownInk.add(id);
  }
  return {
    lines: safeLines,
    inks: referenced(inks, shownInk),
    files: referenced(files, shownFiles),
  };
}
