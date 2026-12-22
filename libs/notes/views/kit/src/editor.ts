import type { Color, FileMeta, Ink, Paper, Stroke } from "@notes/contract";
import { say } from "@notes/words";
import { fileBadge, formatBytes, isImageMime, showLightbox } from "./attachments";
import { sameFiles } from "./changes";
import { arrange, composingKey, iconButton, make } from "./dom";
import {
  capture,
  captureShape,
  erased,
  erases,
  finished,
  NEW_DRAWING,
  tall,
  tooShort,
} from "./drawing";
import type { LoadedFile } from "./files";
import {
  inDrawing,
  inkSheet,
  type Nib,
  PAGE,
  type Point,
  redraw,
  resize,
  sameInks,
  sameSketch,
  scaleOf,
  sheet,
  strokeId,
  WIDE,
} from "./ink";
import { renderInline } from "./inline";
import { Chosen, loop } from "./lasso";
import {
  BLANK,
  type Change,
  cut,
  ended,
  indentLine,
  insert,
  insertBlock,
  isListKind,
  isNonEditableBlock,
  isTextLine,
  joinBack,
  joinForward,
  type Line,
  type LineKind,
  nearest,
  type Place,
  print,
  setLineKind,
  split,
  toggled,
  typed,
  words,
} from "./lines";
import type { Sketch } from "./pencil";
import { DEFAULT_PRESETS, ERASERS, type Mode, nibOf, type ShapeKind } from "./pens";
import { boundsOf, lowest, recolored, shifted } from "./shapes";
import { defaultTableLines, renderTableBlock } from "./table";
import type { InlineFormat, InsertAction } from "./toolbar";
import { reanchor, Writing } from "./writing";

type Inks = Readonly<Record<string, Ink>>;
type Files = Readonly<Record<string, FileMeta>>;
type Input = "mixed" | "handwriting" | "keyboard";

export interface Page {
  readonly lines: readonly Line[];
  readonly inks: Inks;
  readonly files: Files;
}

interface Hooks {
  changed(): void;
  /** Whether a stroke or a word is under way, which nothing from elsewhere may interrupt. */
  held(on: boolean): void;
  erased(): void;
  saveInk(strokes: readonly Stroke[]): void;
  copied(line: number): void;
  getFile(id: string): LoadedFile | undefined;
  saveFile(id: string, meta: FileMeta): void;
  showFile?: ((path: string) => void) | undefined;
  attachFiles(files: readonly File[]): void;
  linkClicked(url: string): void;
  surfacesChanged(): void;
  selectionChanged(): void;
  typed(): void;
  slashChanged(query: string | undefined, anchor: DOMRect | undefined): void;
}

interface Turn extends Partial<Page> {
  readonly lines: readonly Line[];
  readonly caret?: Place | undefined;
}

interface Selected {
  readonly from: Place;
  readonly to: Place;
  readonly collapsed: boolean;
}

interface Moment {
  readonly page: Page;
  readonly caret: Place | undefined;
}

interface Gesture {
  cancel(): void;
}

interface Hosted {
  readonly id: string;
  readonly ink: Ink;
  readonly before: Moment;
  readonly view: ReturnType<typeof scaleOf>;
  readonly nib: Nib;
  readonly eraserRadius: number;
  readonly mode: Mode;
}

interface Lassoed {
  readonly id: string;
  readonly strokes: ReadonlySet<number>;
}

const MOST_UNDO = 200;
const MOST_IMAGE_HEIGHT = WIDE * 4;
const TYPING_PAUSE = 800;
const INLINE_SYNTAX = /(\*\*|~~|`|\*[^*\s]|https?:\/\/|\[[^\]]+\]\(http)/;

function alike(one: Page, other: Page): boolean {
  return (
    one.lines.length === other.lines.length &&
    one.lines.every(
      (line, at) =>
        line.kind === other.lines[at]?.kind &&
        line.text === other.lines[at]?.text &&
        line.indent === other.lines[at]?.indent &&
        line.ordinal === other.lines[at]?.ordinal &&
        line.lang === other.lines[at]?.lang,
    ) &&
    sameInks(one.inks, other.inks) &&
    sameFiles(one.files, other.files)
  );
}

function drawingId(line: Line): string | undefined {
  if (line.kind === "file") return `file:${line.text}`;
  return line.kind === "ink" ? line.text : undefined;
}

function unchanged(before: Page, after: Page, id: string): boolean {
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

function isBlockElement(node: unknown): boolean {
  if (!(node instanceof HTMLElement)) return false;
  const k = node.dataset.kind;
  return k === "ink" || k === "file" || k === "hr" || k === "code" || k === "table-block";
}

function runOf(target: EventTarget | null): HTMLElement | null {
  return target instanceof Element ? target.closest<HTMLElement>(".text") : null;
}

/** The line of an element that the browser made. It copies the attributes of the one beside it. */
function likeness({ dataset: { kind, indent, ordinal } }: HTMLElement): Line {
  return {
    kind: (kind as LineKind) ?? "text",
    text: "",
    ...(indent && { indent: Number(indent) }),
    ...(kind === "ol" && { ordinal: Number(ordinal ?? 1) }),
  };
}

function tidy(element: HTMLElement): boolean {
  const only = element.childNodes.length === 1 ? element.firstChild : null;
  if (only instanceof Text) return only.data !== "" && !only.data.includes("\n");
  return only instanceof HTMLElement && only.tagName === "BR";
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

export class Editor {
  readonly root = document.createElement("div");
  readonly rest = document.createElement("div");
  readonly writing = new Writing(this.root, this.rest);
  tasks = true;
  drawWithPointer = false;
  searchQuery = "";
  shapeKind: ShapeKind = "line";
  paperDay = "";
  nib: Nib = nibOf("pen", DEFAULT_PRESETS[0]);
  eraserRadius: number = ERASERS[1];
  private readonly hooks: Hooks;
  /** The name of the page that shows. */
  leaf = "";
  private page: Page = { lines: [BLANK], inks: {}, files: {} };
  private printed: { readonly lines: readonly Line[]; readonly text: string } | undefined;
  private typingLine: number | undefined;
  private elements: HTMLElement[] = [];
  private past: Moment[] = [];
  private future: Moment[] = [];
  private typedAt = 0;
  /** Where a word is being composed: a run of text, a cell or a block of code. */
  private composing: HTMLElement | undefined;
  private armed = -1;
  private activeLine = -1;
  private doing: Mode = "pen";
  private gesture: Gesture | undefined;
  private hosted: Hosted | undefined;
  private chosen: Lassoed | undefined;
  private marks: Chosen | undefined;
  private drawings = new Map<string, HTMLElement>();
  private readonly unfilled = new Set<HTMLElement>();
  private filler: IntersectionObserver | undefined;
  private filling = 0;
  scroller: HTMLElement | undefined;
  private editable = true;
  private accepting: Input = "mixed";
  private name = "";

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.className = "lines";
    this.root.setAttribute("role", "group");
    this.rest.className = "rest";
    this.root.addEventListener("beforeinput", (event) => this.before(event));
    this.root.addEventListener("input", (event) => this.onInput(event));
    this.root.addEventListener("keydown", (event) => this.key(event));
    this.root.addEventListener("compositionstart", ({ target }) => {
      this.composing = target as HTMLElement;
      this.hooks.held(true);
      this.remember();
    });
    this.root.addEventListener("compositionend", () => this.composed());
    this.root.addEventListener("focusout", () => {
      requestAnimationFrame(() => {
        if (!this.root.contains(document.activeElement)) {
          this.setActiveLine(-1);
          this.hooks.slashChanged(undefined, undefined);
          this.hooks.selectionChanged();
        }
      });
    });
    document.addEventListener("selectionchange", () => this.onSelectionChange());

    for (const surface of [this.root, this.rest, this.writing.layer]) {
      surface.addEventListener("pointerdown", (event) => this.pencil(event));
      surface.addEventListener("touchstart", (event) => this.hold(event), { passive: false });
      surface.addEventListener("click", (event) => {
        if (event.pointerType === "pen" || (this.drawWithPointer && this.surface(event.target)))
          return;
        if (!this.marks?.holds(event.target)) this.unchoose();
      });
    }
    this.writing.layer.addEventListener("keydown", (event) => {
      if (this.chosen && (event.key === "Delete" || event.key === "Backspace")) {
        event.preventDefault();
        this.discard();
      } else this.key(event);
    });
    this.rest.addEventListener("click", (event) => {
      if (event.pointerType !== "pen" && !this.drawWithPointer) this.writeOn(event.clientY);
    });
    this.render();
  }

  get lines(): readonly Line[] {
    return this.page.lines;
  }

  get markdown(): string {
    const { lines } = this.page;
    if (this.printed?.lines !== lines) this.printed = { lines, text: print(lines) };
    return this.printed.text;
  }

  get inks(): Inks {
    return this.page.inks;
  }

  get files(): Files {
    return this.page.files;
  }

  get writable(): boolean {
    return this.editable;
  }

  set writable(writable: boolean) {
    if (writable === this.editable) return;
    this.editable = writable;
    if (!writable) this.chosen = undefined;
    this.render();
  }

  get input(): Input {
    return this.accepting;
  }

  set input(input: Input) {
    this.accepting = input;
    this.chosen = undefined;
    if (input === "handwriting") {
      const active = document.activeElement;
      if (active instanceof HTMLElement && this.root.contains(active)) active.blur();
      const selection = getSelection();
      if (selection?.anchorNode && this.root.contains(selection.anchorNode))
        selection.removeAllRanges();
      this.activeLine = -1;
    }
    this.render();
  }

  private get canType(): boolean {
    return this.editable && this.input !== "handwriting";
  }

  set label(name: string) {
    this.name = name;
    this.root.setAttribute("aria-label", name);
    for (const run of this.root.querySelectorAll(":scope > .text"))
      run.setAttribute("aria-label", name);
  }

  get mode(): Mode {
    return this.doing;
  }

  set mode(mode: Mode) {
    this.doing = mode;
    if (mode !== "lasso") this.unchoose();
  }

  get canUndo(): boolean {
    return this.editable && this.past.length > 0;
  }

  get canRedo(): boolean {
    return this.editable && this.future.length > 0;
  }

  undo(focus = false): void {
    this.step(this.past, this.future, focus);
  }

  redo(focus = false): void {
    this.step(this.future, this.past, focus);
  }

  setSearchQuery(query: string): void {
    if (this.searchQuery === query) return;
    this.searchQuery = query;
    this.refreshPreviews();
  }

  refreshFile(id: string): void {
    for (const [at, old] of this.elements.entries()) {
      if (old.dataset.file !== id) continue;
      const fresh = this.fileBlock(id);
      if (this.unfilled.delete(old)) this.filler?.unobserve(old);
      old.replaceWith(fresh);
      this.elements[at] = fresh;
      if (this.chosen && this.chosen.id === old.dataset.ink) this.mark();
    }
    this.hooks.surfacesChanged();
  }

  activeKind(): LineKind | undefined {
    const line = this.lineInHand();
    return line === undefined ? undefined : this.lines[line]?.kind;
  }

  selectedText(): string {
    const sel = this.selected();
    // Places in a line that shows its marks drawn are none in its text.
    const chosen = sel && this.elements.slice(sel.from.line, sel.to.line + 1);
    if (sel && !sel.collapsed && !chosen?.some((element) => element.dataset.preview === "true"))
      return words(this.lines, sel.from, ended(this.lines, sel.from, sel.to));
    const native = getSelection();
    return native?.anchorNode && this.root.contains(native.anchorNode) ? native.toString() : "";
  }

  selectionRect(): DOMRect | undefined {
    const sel = getSelection();
    if (!sel || sel.isCollapsed || !sel.rangeCount || !sel.anchorNode) return undefined;
    if (!this.root.contains(sel.anchorNode)) return undefined;
    const rect = sel.getRangeAt(0).getBoundingClientRect();
    return rect.width > 0 || rect.height > 0 ? rect : undefined;
  }

  applyInline(fmt: InlineFormat): void {
    if (!this.editable) return;
    const sel = this.selected();
    if (!sel) return;
    const markers: Record<InlineFormat, string> = {
      bold: "**",
      italic: "*",
      strike: "~~",
      code: "`",
    };
    const m = markers[fmt];
    const { from, to } = sel;
    const line = this.lines[from.line];
    if (from.line !== to.line || !line || !isTextLine(line)) return;
    const before = line.text.slice(0, from.at);
    const chosen = line.text.slice(from.at, to.at);
    const after = line.text.slice(to.at);

    let nextText: string;
    let nextAt: number;
    if (chosen.startsWith(m) && chosen.endsWith(m) && chosen.length >= m.length * 2) {
      const inner = chosen.slice(m.length, -m.length);
      nextText = before + inner + after;
      nextAt = from.at + inner.length;
    } else if (before.endsWith(m) && after.startsWith(m)) {
      nextText = before.slice(0, -m.length) + chosen + after.slice(m.length);
      nextAt = from.at - m.length + chosen.length;
    } else {
      nextText = `${before}${m}${chosen}${m}${after}`;
      nextAt = chosen ? to.at + m.length * 2 : from.at + m.length;
    }
    this.apply({
      lines: this.lines.with(from.line, { ...line, text: nextText }),
      caret: { line: from.line, at: nextAt },
    });
  }

  applyBlock(action: InsertAction, stripSlash = false): void {
    if (!this.editable) return;
    const sel = this.selected();
    const index = sel?.to.line ?? this.lineInHand() ?? Math.max(0, this.lines.length - 1);
    const target = this.lines[index];
    const lines =
      stripSlash && target?.kind === "text" && target.text.startsWith("/")
        ? this.lines.with(index, BLANK)
        : this.lines;

    if (action === "file") {
      if (lines !== this.lines) this.apply({ lines, caret: { line: index, at: 0 } });
      return;
    }

    if (action === "table") {
      const rows = defaultTableLines().map((text): Line => ({ kind: "table", text }));
      const change = insertBlock(lines, index, ...rows);
      this.apply({ lines: change.lines });
      const table = this.lineAt(change.caret.line - 1);
      requestAnimationFrame(() => table?.querySelector("th")?.focus());
      return;
    }

    if (action === "ink") {
      this.insertDrawing(lines, index);
      return;
    }

    if (action === "timestamp") {
      const stamp = new Intl.DateTimeFormat(undefined, {
        dateStyle: "medium",
        timeStyle: "short",
      }).format(new Date());
      const cur = lines[index];
      if (cur && isTextLine(cur)) {
        const at = stripSlash ? 0 : (sel?.to.at ?? cur.text.length);
        const text = cur.text.slice(0, at) + stamp + cur.text.slice(at);
        this.apply({
          lines: lines.with(index, { ...cur, text }),
          caret: { line: index, at: at + stamp.length },
        });
      }
      return;
    }

    const change = setLineKind(lines, index, action, this.tasks);
    if (change.lines === this.lines) return;
    const code = change.lines[index]?.kind === "code";
    this.apply(code ? { lines: change.lines } : change);
    if (code) this.focusCode(index);
  }

  insertSketch(sketch?: Sketch): void {
    if (this.editable) this.insertDrawing(this.lines, this.lineInHand(), sketch);
  }

  artworkTarget(): string | undefined {
    const line = this.lines[this.current() ?? -1];
    if (line) return line.kind === "ink" ? line.text : undefined;
    const view = this.scroller?.getBoundingClientRect();
    if (!view) return;
    let best: string | undefined;
    let most = 0;
    for (const [id, element] of this.drawings) {
      const box = element.getBoundingClientRect();
      const seen = Math.min(view.bottom, box.bottom) - Math.max(view.top, box.top);
      if (seen > most) [best, most] = [id, seen];
    }
    return best;
  }

  illustrate(id: string, sketch: Sketch | undefined): void {
    const ink = this.inks[id];
    if (!this.editable || !ink || this.gesture) return;
    const height = Math.max(ink.height, sketch?.height ?? 0);
    if (height === ink.height && sameSketch(ink.sketch, sketch?.paths)) return;
    const { sketch: _old, ...paper } = ink;
    const next = sketch ? { ...paper, height, sketch: sketch.paths } : paper;
    this.apply({ lines: this.lines, inks: { ...this.inks, [id]: next } });
  }

  setPaper(paper: Paper | undefined): void {
    if (!this.editable || this.activePaper() === paper) return;
    this.remember();
    const strokes = this.inks[PAGE]?.strokes ?? [];
    const inks = { ...this.inks };
    if (strokes.length || paper) inks[PAGE] = { height: WIDE, strokes, ...(paper && { paper }) };
    else delete inks[PAGE];
    this.page = { ...this.page, inks };
    this.layoutWriting();
    this.hooks.changed();
  }

  activePaper(): Paper | undefined {
    return this.inks[PAGE]?.paper;
  }

  private layoutWriting(): void {
    this.writing.template(this.activePaper(), this.paperDay);
    this.writing.show(this.inks[PAGE], this.lines, this.elements);
  }

  private replaceLines(lines: readonly Line[], inks = this.inks, files = this.files): void {
    const page = inks[PAGE];
    if (page) {
      const moved = reanchor(page, this.lines, lines);
      if (moved !== page) inks = { ...inks, [PAGE]: moved };
    }
    this.page = canonicalPage(lines, inks, files);
  }

  private insertDrawing(base: readonly Line[], at = base.length - 1, sketch?: Sketch): void {
    const id = crypto.randomUUID().slice(0, 8);
    const { lines, caret } = insertBlock(base, at, { kind: "ink", text: id });
    const ink = {
      height: sketch?.height ?? NEW_DRAWING,
      strokes: [],
      ...(sketch && { sketch: sketch.paths }),
    };
    this.apply({ lines, inks: { ...this.inks, [id]: ink } });
    this.lineAt(caret.line - 1)?.scrollIntoView({ block: "nearest" });
  }

  insertAttachment(id: string, meta: FileMeta, surface?: string): void {
    if (!this.editable) return;
    const at = surface
      ? this.lines.findIndex((line) => line.kind === "ink" && line.text === surface)
      : (this.lineInHand() ?? this.lines.length - 1);
    if (at < 0) return;
    const file: Line = { kind: "file", text: id };
    const drawing = surface && this.inks[surface];
    // An empty drawing makes room for the picture that was meant for it.
    const blank = drawing && !drawing.strokes.length && !drawing.sketch;
    const { lines, caret } = blank
      ? { lines: this.lines.with(at, file), caret: { line: at + 1, at: 0 } }
      : insertBlock(this.lines, at, file);
    const line = Math.min(caret.line, lines.length - 1);
    this.apply({ lines, caret: { line, at: 0 }, files: { ...this.files, [id]: meta } });
  }

  paint(color: Color | undefined): boolean {
    const { chosen } = this;
    const ink = chosen && this.visibleInk(chosen.id);
    if (!chosen || !ink) return false;
    const kept: number[] = [];
    const strokes = ink.strokes.map((stroke) => {
      if (!chosen.strokes.has(stroke.id)) return stroke;
      const next = stroke.tool === "marker" ? (color ?? stroke.color) : color;
      const painted = next === stroke.color ? stroke : recolored(stroke, next, strokeId());
      kept.push(painted.id);
      return painted;
    });
    this.edit(chosen.id, strokes, kept);
    return true;
  }

  discard(): void {
    const { chosen } = this;
    const ink = chosen && this.visibleInk(chosen.id);
    if (!chosen || !ink) return;
    this.edit(
      chosen.id,
      ink.strokes.filter((stroke) => !chosen.strokes.has(stroke.id)),
      [],
    );
  }

  selectedStrokes(): Stroke[] {
    const { chosen } = this;
    if (!chosen) return [];
    return (
      this.visibleInk(chosen.id)?.strokes.filter((stroke) => chosen.strokes.has(stroke.id)) ?? []
    );
  }

  private duplicate(): void {
    const { chosen } = this;
    const ink = chosen && this.visibleInk(chosen.id);
    if (!chosen || !ink) return;
    const selected = this.selectedStrokes();
    const box = boundsOf(selected);
    if (!box) return;
    const offset = (start: number, end: number, limit: number) =>
      end + 24 <= limit ? 24 : -Math.min(24, Math.max(0, start));
    const dx = offset(box.left, box.right, WIDE);
    const dy = offset(box.top, box.bottom, chosen.id.startsWith("file:") ? ink.height : Infinity);
    const copies = selected.map((stroke) => shifted(stroke, dx, dy, strokeId()));
    this.edit(
      chosen.id,
      [...ink.strokes, ...copies],
      copies.map((stroke) => stroke.id),
    );
  }

  private visibleInk(id: string): Ink | undefined {
    return id === PAGE ? this.writing.ink : this.inks[id];
  }

  private surfaceFor(id: string): HTMLElement | undefined {
    if (id === PAGE) return this.writing.layer;
    return this.lineAt(this.lines.findIndex((line) => drawingId(line) === id));
  }

  penDown(x: number, y: number): void {
    const surface = this.surface(document.elementFromPoint(x, y));
    if (!surface || !this.editable || this.gesture) return;
    this.unchoose();
    const before = this.now();
    const drawing = this.startDrawing(surface);
    if (!drawing) return;
    this.hooks.held(true);
    const { id, ink, svg } = drawing;
    this.hosted = {
      id,
      ink,
      before,
      view: scaleOf(svg),
      nib: this.nib,
      eraserRadius: this.eraserRadius,
      mode: this.doing,
    };
    this.gesture = {
      cancel: () => {
        this.hosted = undefined;
      },
    };
  }

  penUp(
    samples: readonly number[],
    straight: boolean,
    erasing: boolean,
  ): true | DOMRect | undefined {
    const { hosted } = this;
    if (!hosted) return;
    [this.hosted, this.gesture] = [undefined, undefined];
    const { view, mode, eraserRadius } = hosted;
    const line: Point[] = [];
    for (let at = 0; view.scale && at + 2 < samples.length; at += 3) {
      line.push(
        inDrawing(
          view,
          samples[at]! / 100,
          samples[at + 1]! / 100,
          mode === "pen" ? samples[at + 2]! / 1000 : 0,
        ),
      );
    }
    const kind = straight ? "shape" : this.input === "handwriting" ? "handwriting" : "drawing";
    const drawn =
      !line.length || (mode === "shape" && tooShort(line[0]!, line.at(-1)!))
        ? undefined
        : erasing
          ? erased(hosted.ink, line, eraserRadius)
          : finished(hosted.ink, line, hosted.nib, kind, view.limit);
    this.lifted(hosted.id, hosted.ink, drawn, hosted.before);
    if (
      drawn &&
      drawn.strokes.length > hosted.ink.strokes.length &&
      this.visibleInk(hosted.id)?.strokes.at(-1)?.id === drawn.strokes.at(-1)?.id
    )
      return true;
    if (!drawn || drawn.strokes.length >= hosted.ink.strokes.length) return;
    const kept = new Set(drawn.strokes);
    const removed = boundsOf(hosted.ink.strokes.filter((stroke) => !kept.has(stroke)));
    if (!removed) return;
    return new DOMRect(
      view.box.left + (removed.left - eraserRadius) / view.scale,
      view.box.top + (removed.top - eraserRadius) / view.scale,
      (removed.right - removed.left + 2 * eraserRadius) / view.scale,
      (removed.bottom - removed.top + 2 * eraserRadius) / view.scale,
    );
  }

  penCancel(): void {
    this.marks?.cancelDrag();
    this.abandon();
  }

  unchoose(): boolean {
    if (!this.chosen) return false;
    this.chosen = undefined;
    this.mark();
    return true;
  }

  /** Shows a page. The one that shows already keeps the caret, and what is under way. */
  show(leaf: string, page: Page): void {
    const again = leaf === this.leaf;
    const clean = canonicalPage(page.lines, page.inks, page.files);
    if (again && (this.gesture || this.composing || alike(clean, this.page))) return;
    if (!again) this.finish();
    const caret = again ? this.selected()?.to : undefined;
    const line = caret ? this.lines[caret.line] : undefined;
    this.leaf = leaf;
    this.page = clean;
    [this.past, this.future] = [[], []];
    this.activeLine = caret?.line ?? -1;
    this.render();
    if (!caret || !line) return;
    const near = nearest(clean.lines, line, caret.line);
    const at =
      near >= 0 && Math.abs(near - caret.line) <= 8
        ? near
        : Math.min(caret.line, clean.lines.length - 1);
    this.put({ line: at, at: Math.min(caret.at, clean.lines[at]?.text.length ?? 0) });
  }

  /** Ends what is under way, while the page that it is for still shows. */
  finish(): void {
    this.abandon();
    const active = document.activeElement;
    if (active instanceof HTMLElement && this.root.contains(active)) active.blur();
    if (this.composing) this.composed();
  }

  private composed(): void {
    const run = runOf(this.composing ?? null);
    this.composing = undefined;
    if (run) this.read(run);
    this.free();
  }

  /** What came from elsewhere can show once the work at hand is on the page. */
  private free(): void {
    queueMicrotask(() => {
      if (!this.gesture && !this.composing) this.hooks.held(false);
    });
  }

  focusEnd(): void {
    const last = this.lines.findLastIndex(isTextLine);
    if (last >= 0) this.put({ line: last, at: this.lines[last]?.text.length ?? 0 });
  }

  focusStart(): void {
    const first = this.lines.findIndex(isTextLine);
    if (first >= 0) this.put({ line: first, at: 0 });
  }

  // The caret and not its line: a paragraph or a block of code can be taller than what a keyboard leaves.
  reveal(): void {
    const active = document.activeElement;
    if (!active || !this.root.contains(active)) return;
    const selection = getSelection();
    const caret =
      selection?.rangeCount && active.contains(selection.focusNode)
        ? selection.getRangeAt(0).getClientRects()[0]
        : undefined;
    if (!caret || !this.scroller) {
      (this.elements[this.current() ?? -1] ?? active).scrollIntoView({ block: "nearest" });
      return;
    }
    const view = this.scroller.getBoundingClientRect();
    const below = caret.bottom + caret.height - view.bottom;
    const above = caret.top - caret.height - view.top;
    if (below > 0) this.scroller.scrollTop += below;
    else if (above < 0) this.scroller.scrollTop += above;
  }

  current(): number | undefined {
    const active = document.activeElement;
    if (
      active instanceof HTMLElement &&
      isBlockElement(active) &&
      active.parentElement === this.root
    )
      return this.lineOf(active);
    return active && this.root.contains(active) ? this.selected()?.to.line : undefined;
  }

  // A table is one element for all of its lines, and its cells and code have a caret of their own.
  private lineInHand(): number | undefined {
    const block = document.activeElement?.closest<HTMLElement>(".table-wrap, .code-block");
    const line = block ? this.elements.lastIndexOf(block) : -1;
    return line < 0 ? this.current() : line;
  }

  toggle(line: number): void {
    if (!this.editable || !this.tasks || !this.lines[line]) return;
    const focused = this.root.contains(document.activeElement);
    const caret = focused ? (this.selected()?.to ?? { line, at: 0 }) : undefined;
    const top = this.scroller?.scrollTop;
    this.apply({ lines: toggled(this.lines, line), caret }, false);
    if (this.scroller && top !== undefined) this.scroller.scrollTop = top;
  }

  lineAt(index: number): HTMLElement | undefined {
    return this.elements[index];
  }

  lineOf(element: Node | undefined): number {
    return this.elements.indexOf(element as HTMLElement);
  }

  wordsOf(line: number): string {
    return words(this.lines, { line, at: 0 }, { line, at: this.lines[line]?.text.length ?? 0 });
  }

  private onSelectionChange(): void {
    this.clampCaretIntoLine();
    const sel = this.selected();
    if (sel?.collapsed) this.setActiveLine(sel.to.line);
    this.checkSlash(sel);
    this.hooks.selectionChanged();
  }

  private clampCaretIntoLine(): void {
    const selection = getSelection();
    if (!selection || !selection.isCollapsed || !selection.anchorNode) return;
    const node = selection.anchorNode;
    if (!(node instanceof HTMLElement) || !node.classList.contains("text")) return;
    if (!this.root.contains(node)) return;
    const children = [...node.children].filter((c): c is HTMLElement => c instanceof HTMLElement);
    if (!children.length) return;
    const at = Math.min(selection.anchorOffset, children.length - 1);
    const target = children[at] ?? children[0];
    if (!target) return;
    const lineIndex = this.elements.indexOf(target);
    if (lineIndex >= 0) this.put({ line: lineIndex, at: 0 }, false);
  }

  private setActiveLine(next: number): void {
    if (next === this.activeLine) return;
    const prev = this.activeLine;
    this.activeLine = next;
    if (prev >= 0) this.syncLineDisplay(prev, false);
    if (next >= 0) this.syncLineDisplay(next, true);
  }

  private refreshPreviews(): void {
    for (let i = 0; i < this.lines.length; i += 1) {
      if (i !== this.activeLine) this.syncLineDisplay(i, false);
    }
  }

  private syncLineDisplay(index: number, raw: boolean): void {
    const line = this.lines[index];
    const el = this.elements[index];
    if (!line || !el || !isTextLine(line)) return;
    const drawn = el.dataset.preview === "true";
    if (!drawn && (raw || !this.isRich(line))) return;
    const at = drawn ? this.selected()?.to : undefined;
    this.dressLine(el, line, raw);
    if (at?.line === index && !el.dataset.preview && document.activeElement?.contains(el))
      this.put({ line: index, at: Math.min(at.at, line.text.length) }, false);
  }

  private isRich({ text }: Line): boolean {
    return INLINE_SYNTAX.test(text) || this.searchQuery.length > 0;
  }

  /** Shows a line with its marks drawn, or as it is written while the caret is in it. */
  private dressLine(element: HTMLElement, line: Line, raw: boolean): void {
    if (raw || !this.isRich(line)) {
      delete element.dataset.preview;
      element.replaceChildren(line.text || document.createElement("br"));
    } else {
      element.dataset.preview = "true";
      const onLink = (url: string) => this.hooks.linkClicked(url);
      element.replaceChildren(renderInline(line.text, { onLink }, this.searchQuery));
    }
  }

  private checkSlash(sel: Selected | undefined): void {
    const line = sel?.collapsed && this.canType ? this.lines[sel.to.line] : undefined;
    const asks = line?.kind === "text" && line.text.startsWith("/") && !line.text.includes(" ");
    if (!sel || !line || !asks) this.hooks.slashChanged(undefined, undefined);
    else
      this.hooks.slashChanged(
        line.text.slice(1),
        this.lineAt(sel.to.line)?.getBoundingClientRect(),
      );
  }

  private disarm(): void {
    if (this.armed < 0) return;
    this.lineAt(this.armed)?.classList.remove("armed");
    this.armed = -1;
  }

  private render(): void {
    this.abandon();
    this.disarm();
    const { lines } = this.page;
    const runs = [...this.root.querySelectorAll<HTMLElement>(":scope > .text")];
    const drawings = this.drawings;
    this.drawings = new Map();
    const children: HTMLElement[] = [];
    const elements: HTMLElement[] = [];
    let run: HTMLElement | undefined;
    while (elements.length < lines.length) {
      const line = lines[elements.length]!;
      if (isTextLine(line)) {
        if (!run) {
          run = runs.shift() ?? this.run();
          run.contentEditable = String(this.canType);
          run.replaceChildren();
          children.push(run);
        }
        const element = this.element(line, elements.length);
        run.append(element);
        elements.push(element);
        continue;
      }
      run = undefined;
      const rows = [line.text];
      while (line.kind === "table" && lines[elements.length + rows.length]?.kind === "table")
        rows.push(lines[elements.length + rows.length]!.text);
      const block = this.block(line, rows, drawings);
      children.push(block);
      elements.push(...rows.map(() => block));
    }

    this.elements = elements;
    arrange(this.root, children);
    this.layoutWriting();
    for (const element of this.unfilled) {
      if (element.isConnected) continue;
      this.unfilled.delete(element);
      this.filler?.unobserve(element);
    }
    this.mark();
  }

  private block(line: Line, rows: string[], drawings: Map<string, HTMLElement>): HTMLElement {
    switch (line.kind) {
      case "ink":
        return this.drawing(line.text, drawings);
      case "file":
        return this.fileBlock(line.text);
      case "code":
        return this.codeBlock(line);
      case "table":
        return this.tableBlock(rows);
      default:
        return this.divider();
    }
  }

  private tableBlock(rows: readonly string[]): HTMLElement {
    const block = renderTableBlock(rows, this.canType, {
      onChange: (rows, structure) => {
        const lines = rows.map((text): Line => ({ kind: "table", text }));
        this.rewrite(block, lines, structure);
      },
      onRemove: () => this.remove(block),
      onExit: (by) => this.leaveBlock(block, by),
    });
    return block;
  }

  private divider(): HTMLElement {
    const block = make("div", "ln hr-block");
    block.dataset.kind = "hr";
    block.tabIndex = 0;
    block.setAttribute("role", "separator");
    block.append(document.createElement("hr"));
    if (this.editable) {
      const remove = iconButton("hr-del", "close", say("Remove"));
      remove.addEventListener("pointerdown", (event) => event.preventDefault());
      remove.addEventListener("click", (event) => {
        event.stopPropagation();
        this.remove(block);
      });
      block.append(remove);
    }
    return block;
  }

  private run(): HTMLElement {
    const run = document.createElement("div");
    run.className = "text";
    run.setAttribute("role", "textbox");
    run.setAttribute("aria-multiline", "true");
    run.setAttribute("aria-label", this.name);
    return run;
  }

  private element(line: Line, index: number): HTMLElement {
    const element = document.createElement("div");
    element.className = "ln";
    element.dataset.kind = line.kind;
    if (line.indent) element.dataset.indent = String(line.indent);
    if (line.kind === "ol") element.dataset.ordinal = String(line.ordinal ?? 1);
    this.dressLine(element, line, index === this.activeLine);
    return element;
  }

  private codeBlock({ text, lang = "" }: Line): HTMLElement {
    const wrap = make("div", "ln code-block");
    wrap.dataset.kind = "code";
    wrap.tabIndex = 0;
    const name = document.createElement("input");
    const body = document.createElement("pre");
    const write = () => {
      const lang = name.value.trim();
      const text = body.textContent ?? "";
      this.rewrite(wrap, [{ kind: "code", text, ...(lang && { lang }) }]);
    };
    name.className = "code-lang";
    name.type = "text";
    name.value = lang;
    name.placeholder = say("Code");
    name.disabled = !this.canType;
    name.addEventListener("input", write);

    const actions = make("div", "code-actions");
    const copy = iconButton("code-btn", "copy", say("Copy code"));
    copy.addEventListener("click", () => this.hooks.copied(this.lineOf(wrap)));
    actions.append(copy);
    if (this.editable) {
      const remove = iconButton("code-btn danger", "trash", say("Remove"));
      remove.addEventListener("click", () => this.remove(wrap));
      actions.append(remove);
    }
    const head = make("div", "code-head");
    head.append(name, actions);

    body.className = "code-body";
    body.textContent = text;
    if (this.canType) {
      body.contentEditable = "plaintext-only";
      body.addEventListener("input", write);
      body.addEventListener("keydown", (event) => {
        if (composingKey(event)) return;
        if (event.key === "Tab") {
          event.preventDefault();
          document.execCommand("insertText", false, "  ");
        } else if (event.key === "Backspace" && !body.textContent) {
          event.preventDefault();
          const line = this.lineOf(wrap);
          this.apply({ lines: this.lines.with(line, BLANK), caret: { line, at: 0 } });
        }
      });
    }
    wrap.append(head, body);
    return wrap;
  }

  private fileBlock(id: string): HTMLElement {
    const meta = this.files[id] ?? {
      name: say("Attachment"),
      mime: "application/octet-stream",
      size: 0,
    };
    const loaded = this.hooks.getFile(id);
    const wrap = make("div", "ln file-block");
    wrap.dataset.kind = "file";
    wrap.dataset.file = id;
    wrap.tabIndex = 0;

    const image = isImageMime(meta.mime, meta.name) && !!loaded?.data;
    const actions = make("div", "file-actions");
    if (image) actions.addEventListener("click", (event) => event.stopPropagation());
    const path = meta.localPath;
    const showFile = this.hooks.showFile;
    if (!image && path && showFile) {
      const show = iconButton("file-btn", "folder", say("Show in folder"));
      show.addEventListener("click", () => showFile(path));
      actions.append(show);
    }
    if (loaded?.data) {
      const save = iconButton("file-btn", "save", say("Save file"));
      save.addEventListener("click", () => this.hooks.saveFile(id, meta));
      actions.append(save);
    }
    if (this.editable) {
      const remove = iconButton("file-btn danger", "trash", say("Remove"));
      remove.addEventListener("click", () => this.remove(wrap));
      actions.append(remove);
    }

    if (image) {
      const src = `data:${loaded.mime || meta.mime};base64,${loaded.data}`;
      const key = `file:${id}`;
      wrap.classList.add("is-image");
      const img = document.createElement("img");
      img.className = "file-img";
      img.alt = meta.name;
      img.draggable = false;
      const display = (ink: Ink) => {
        wrap.dataset.ink = key;
        img.style.aspectRatio = `${WIDE} / ${ink.height}`;
        wrap.prepend(sheet(ink));
        if (ink.strokes.length) this.later(wrap);
      };
      const ink = this.inks[key];
      if (ink) display(ink);
      else {
        img.addEventListener("load", () => {
          if (!wrap.isConnected || !img.naturalWidth || !img.naturalHeight) return;
          const height = Math.round((WIDE * img.naturalHeight) / img.naturalWidth);
          display({ height: Math.max(1, Math.min(MOST_IMAGE_HEIGHT, height)), strokes: [] });
          this.hooks.surfacesChanged();
        });
      }
      img.src = src;
      img.addEventListener("click", (event) => {
        if (this.editable && (this.drawWithPointer || event.pointerType === "pen")) return;
        showLightbox(
          meta.name,
          src,
          this.inks[key],
          () => this.hooks.saveFile(id, meta),
          this.hooks.surfacesChanged,
        );
      });
      const overlay = make("div", "file-img-bar");
      overlay.append(
        make("span", "file-img-name", `${meta.name} · ${formatBytes(meta.size)}`),
        actions,
      );
      wrap.append(img, overlay);
      return wrap;
    }

    const card = make("div", "file-card");
    const badge = make("span", "file-badge", fileBadge(meta.mime, meta.name));
    const info = make("div", "file-info");
    info.append(make("span", "file-name", meta.name));
    const details = path ? `${formatBytes(meta.size)} · ${path}` : formatBytes(meta.size);
    info.append(make("span", "file-meta", details));
    card.append(badge, info, actions);
    wrap.append(card);
    return wrap;
  }

  /** Gives a block other lines, while its element stays as it is. */
  private rewrite(block: HTMLElement, lines: readonly Line[], step = false): void {
    const from = this.lineOf(block);
    if (from < 0) return;
    const count = this.elements.lastIndexOf(block) + 1 - from;
    if (step || lines.length !== count) this.remember();
    this.replaceLines(this.lines.toSpliced(from, count, ...lines));
    this.elements.splice(from, count, ...lines.map(() => block));
    this.layoutWriting();
    this.hooks.changed();
  }

  private remove(block: HTMLElement): void {
    const from = this.lineOf(block);
    if (from < 0 || !this.editable) return;
    const lines = this.lines.toSpliced(from, this.elements.lastIndexOf(block) + 1 - from);
    const line = lines.findLastIndex((other, at) => at < from && isTextLine(other));
    this.apply({
      lines: lines.length ? lines : [BLANK],
      caret: { line: Math.max(0, line), at: lines[line]?.text.length ?? 0 },
    });
  }

  private leaveBlock(block: HTMLElement, by: -1 | 1): void {
    const from = this.lineOf(block);
    if (from < 0) return;
    const line = by < 0 ? Math.max(0, from - 1) : this.elements.lastIndexOf(block) + 1;
    if (line < this.lines.length)
      this.put({ line, at: by < 0 ? this.lines[line]!.text.length : 0 });
    else this.apply({ lines: [...this.lines, BLANK], caret: { line, at: 0 } });
  }

  private drawing(id: string, before: Map<string, HTMLElement>): HTMLElement {
    let element = before.get(id);
    before.delete(id);
    if (element) {
      element.classList.remove("armed");
    } else {
      element = document.createElement("div");
      element.className = "ln";
      element.dataset.kind = "ink";
      element.dataset.ink = id;
      element.tabIndex = 0;
      element.setAttribute("role", "group");
      element.setAttribute("aria-label", say("Drawing"));
    }
    const ink = this.inks[id];
    const svg = inkSheet(element);
    if (!ink) {
      element.querySelector(":scope > .sketch")?.remove();
      svg?.remove();
    } else if (!svg) {
      element.prepend(sheet(ink));
      this.later(element);
    } else if (this.unfilled.has(element)) {
      resize(svg, ink);
    } else {
      redraw(svg, ink);
    }
    this.drawings.set(id, element);
    return element;
  }

  private later(element: HTMLElement): void {
    this.unfilled.add(element);
    this.filler ??= new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting && entry.target instanceof HTMLElement) this.fill(entry.target);
        }
      },
      { root: this.scroller ?? null, rootMargin: "50% 0px" },
    );
    this.filler.observe(element);
    this.filling ||= requestAnimationFrame(() => {
      this.filling = 0;
      const view = (this.scroller ?? document.documentElement).getBoundingClientRect();
      const seen = [...this.unfilled].filter((element) => {
        const box = element.getBoundingClientRect();
        return box.bottom >= view.top && box.top <= view.bottom;
      });
      for (const element of seen) this.fill(element);
    });
  }

  private fill(element: HTMLElement): void {
    if (!this.unfilled.delete(element)) return;
    this.filler?.unobserve(element);
    const ink = this.inks[element.dataset.ink ?? ""];
    const svg = inkSheet(element);
    if (ink && svg) redraw(svg, ink);
  }

  private placeOf(node: Node, offset: number): Place | undefined {
    const inside = (node instanceof Element ? node : node.parentElement)?.closest(".ln");
    if (!inside) {
      const child = node.childNodes[Math.min(offset, node.childNodes.length - 1)];
      const line = this.lineOf(child);
      return line < 0 ? undefined : { line, at: 0 };
    }
    const line = this.lineOf(inside);
    if (line < 0) return undefined;
    if (isBlockElement(inside)) return { line, at: 0 };
    const before = document.createRange();
    before.selectNodeContents(inside);
    try {
      before.setEnd(node, offset);
    } catch {
      return { line, at: 0 };
    }
    return { line, at: before.toString().length };
  }

  private selected(): Selected | undefined {
    const selection = getSelection();
    const { anchorNode, focusNode } = selection ?? {};
    if (!selection || !anchorNode || !focusNode) return undefined;
    if (anchorNode === this.root || !this.root.contains(anchorNode)) return undefined;
    // Tables and code have a caret of their own.
    const holder = anchorNode instanceof Element ? anchorNode : anchorNode.parentElement;
    if (holder?.closest(".table-wrap, .code-block")) return undefined;
    const anchor = this.placeOf(anchorNode, selection.anchorOffset);
    const focus = this.placeOf(focusNode, selection.focusOffset);
    if (!anchor || !focus) return undefined;
    const forward =
      anchor.line < focus.line || (anchor.line === focus.line && anchor.at <= focus.at);
    return {
      from: forward ? anchor : focus,
      to: forward ? focus : anchor,
      collapsed: selection.isCollapsed,
    };
  }

  private put(place: Place, reveal = true): void {
    if (!this.canType) return;
    const element = this.elements[place.line];
    if (!element) return;
    this.setActiveLine(place.line);
    const selection = getSelection();
    if (isBlockElement(element)) {
      selection?.removeAllRanges();
      element.focus({ preventScroll: true });
    } else {
      const run = element.parentElement;
      if (run !== document.activeElement) run?.focus({ preventScroll: true });
      const text = element.firstChild instanceof Text ? element.firstChild : undefined;
      if (text) selection?.collapse(text, Math.min(place.at, text.length));
      else selection?.collapse(element, 0);
    }
    if (reveal) element.scrollIntoView({ block: "nearest" });
  }

  private typing(): Place | undefined {
    const active = document.activeElement;
    const run = active?.parentElement === this.root && active.classList.contains("text");
    return run ? this.selected()?.to : undefined;
  }

  private now(): Moment {
    const line = this.current();
    return {
      page: this.page,
      caret: this.selected()?.to ?? (line === undefined ? undefined : { line, at: 0 }),
    };
  }

  private remember(moment = this.now()): void {
    this.past.push(moment);
    if (this.past.length > MOST_UNDO) this.past.shift();
    this.future = [];
  }

  /** Makes another page of this one, in one step for undo. Without a caret the focus stays where it is. */
  private apply({ lines, caret, inks, files }: Turn, reveal = true): void {
    this.remember();
    this.typedAt = 0;
    this.replaceLines(lines, inks, files);
    this.activeLine = caret?.line ?? -1;
    this.render();
    if (caret) this.put(caret, reveal);
    this.hooks.changed();
  }

  private step(from: Moment[], to: Moment[], focus: boolean): void {
    if (!this.editable) return;
    const moment = from.pop();
    if (!moment) return;
    const here = this.now();
    to.push(here);
    this.page = moment.page;
    this.activeLine = moment.caret?.line ?? -1;
    this.render();
    const caret = moment.caret ?? here.caret;
    if (focus && caret)
      this.put({ line: Math.min(caret.line, this.lines.length - 1), at: caret.at });
    this.hooks.changed();
  }

  private onInput(event: Event): void {
    const at = this.typingLine;
    this.typingLine = undefined;
    const run = runOf(event.target);
    if (!run) return;
    this.disarm();
    if (at === undefined || !this.readTypedLine(at)) this.read(run);
    this.hooks.typed();
  }

  private readTypedLine(at: number): boolean {
    const node = this.elements[at];
    const line = this.lines[at];
    const selection = getSelection();
    if (
      this.composing ||
      !node ||
      !line ||
      !node.isConnected ||
      !selection?.isCollapsed ||
      !node.contains(selection.anchorNode) ||
      node.dataset.preview === "true" ||
      !tidy(node)
    )
      return false;
    const next = { ...line, text: node.textContent ?? "" };
    if (typed(next, this.tasks) !== next) return false;
    this.page = { ...this.page, lines: this.lines.with(at, next) };
    this.hooks.changed();
    this.checkSlash(this.selected());
    return true;
  }

  private before(event: InputEvent): void {
    this.typingLine = undefined;
    const type = event.inputType;
    if (this.composing || event.isComposing || type === "insertCompositionText") return;
    if (!runOf(event.target)) return;
    this.clampCaretIntoLine();
    if (type === "historyUndo" || type === "historyRedo") {
      event.preventDefault();
      if (type === "historyUndo") this.undo(true);
      else this.redo(true);
      return;
    }
    const selected = this.selected();
    if (!selected) return;
    if (
      type.startsWith("format") ||
      type === "insertOrderedList" ||
      type === "insertUnorderedList"
    ) {
      event.preventDefault();
      return;
    }
    const { lines } = this.page;
    const whole = (): Change =>
      selected.collapsed
        ? { lines, caret: selected.to }
        : cut(lines, selected.from, ended(lines, selected.from, selected.to));
    if (type === "insertParagraph" || type === "insertLineBreak") {
      event.preventDefault();
      const cleared = whole();
      this.apply(split(cleared.lines, cleared.caret));
      return;
    }
    if (type === "insertFromPaste" || type === "insertFromDrop" || type === "insertFromYank") {
      const files = event.dataTransfer?.files;
      if (files?.length) {
        event.preventDefault();
        this.hooks.attachFiles([...files]);
        return;
      }
      event.preventDefault();
      const cleared = whole();
      const pasted = event.dataTransfer?.getData("text/plain") ?? "";
      this.apply(insert(cleared.lines, cleared.caret, pasted, this.tasks));
      return;
    }
    if (!selected.collapsed && selected.from.line !== selected.to.line) {
      event.preventDefault();
      const cleared = whole();
      this.apply(
        event.data ? insert(cleared.lines, cleared.caret, event.data, this.tasks) : cleared,
      );
      return;
    }
    if (selected.collapsed && type.startsWith("delete")) {
      const { line, at } = selected.to;
      if (type.endsWith("Backward") && at === 0) {
        event.preventDefault();
        this.back(line);
        return;
      }
      if (type.endsWith("Forward") && at === (lines[line]?.text.length ?? 0)) {
        event.preventDefault();
        if (lines[line + 1]?.kind === "hr") {
          this.apply({ lines: lines.toSpliced(line + 1, 1), caret: { line, at } });
          return;
        }
        const joined = joinForward(lines, line);
        if (joined) this.apply(joined);
        return;
      }
    }
    const now = event.timeStamp;
    if (now - this.typedAt > TYPING_PAUSE) this.remember();
    this.typedAt = now;
    if (
      selected.from.line === selected.to.line &&
      (type === "insertText" || type === "deleteContentBackward" || type === "deleteContentForward")
    ) {
      const at = selected.from.line;
      const node = this.elements[at];
      const line = this.lines[at];
      const ranges = event.getTargetRanges();
      if (
        node &&
        line &&
        isTextLine(line) &&
        ranges.length === 1 &&
        ranges.every((r) => node.contains(r.startContainer) && node.contains(r.endContainer))
      )
        this.typingLine = at;
    }
  }

  private back(line: number): void {
    const { lines } = this.page;
    const joined = joinBack(lines, line);
    if (joined) {
      this.apply(joined);
    } else if (
      lines[line - 1]?.kind === "hr" ||
      (isNonEditableBlock(lines[line - 1]) && this.armed === line - 1)
    ) {
      this.apply({ lines: lines.toSpliced(line - 1, 1), caret: { line: line - 1, at: 0 } });
    } else if (isNonEditableBlock(lines[line - 1])) {
      this.armed = line - 1;
      this.lineAt(line - 1)?.classList.add("armed");
    }
  }

  /** Takes over what the browser made of a run of lines. */
  private read(run: HTMLElement): void {
    const { previousElementSibling: above, nextElementSibling: below } = run;
    const from = above ? this.elements.lastIndexOf(above as HTMLElement) + 1 : 0;
    const until = below ? this.lineOf(below) : this.lines.length;
    const nodes = [...run.childNodes];
    const kept =
      nodes.length === until - from && nodes.every((n, i) => n === this.lineAt(from + i));
    const { rows, owners } = this.rowsOf(run, kept);
    this.elements.splice(from, until - from, ...owners);
    const caret = this.selected()?.to;
    this.disarm();

    let moved = caret;
    const line = caret && rows[caret.line - from];
    const converted = line && !this.composing ? typed(line, this.tasks) : line;
    if (caret && line && converted && converted !== line) {
      const lost = line.text.length - converted.text.length;
      rows[caret.line - from] = converted;
      moved = { line: caret.line, at: Math.max(0, caret.at - lost) };
      if (converted.kind === "hr") {
        rows.splice(caret.line - from + 1, 0, BLANK);
        moved = { line: caret.line + 1, at: 0 };
      }
    }
    this.replaceLines(this.lines.toSpliced(from, until - from, ...rows));
    const clean =
      kept && moved === caret && owners.every((e) => e.dataset.preview === "true" || tidy(e));
    // Until a word is composed, its line belongs to the browser.
    if (!clean && !this.composing) {
      this.activeLine = moved?.line ?? -1;
      this.render();
      if (converted?.kind === "code") this.focusCode(moved!.line);
      else if (moved) this.put(moved);
    }
    this.hooks.changed();
    this.checkSlash(this.selected());
  }

  /** The lines that stand in a run of text now, and the element that shows each of them. */
  private rowsOf(run: HTMLElement, kept: boolean): { rows: Line[]; owners: HTMLElement[] } {
    const rows: Line[] = [];
    const owners: HTMLElement[] = [];
    const add = (owner: HTMLElement, line: Line, text: string) => {
      rows.push(text === line.text ? line : { ...line, text });
      owners.push(owner);
    };
    let loose = "";
    for (const node of run.childNodes) {
      const text = loose + (node.textContent ?? "");
      const joined = text.replaceAll("\n", "");
      loose = "";
      const line = this.lines[this.lineOf(node)];
      if (!(node instanceof HTMLElement)) {
        // Words beside the lines belong to the line before them, or to the one after.
        const last = rows.pop();
        if (last) rows.push({ ...last, text: last.text + joined });
        else loose = joined;
      } else if (line && node.dataset.preview === "true") add(node, line, line.text);
      else
        for (const part of kept ? [joined] : text.split("\n"))
          add(node, line ?? likeness(node), part);
    }
    if (loose || !rows.length) add(run, BLANK, loose);
    return { rows, owners };
  }

  private focusCode(line: number): void {
    requestAnimationFrame(() =>
      this.lineAt(line)?.querySelector<HTMLElement>(".code-body")?.focus(),
    );
  }

  private key(event: KeyboardEvent): void {
    if (composingKey(event) || !(event.target instanceof HTMLElement)) return;
    if (event.target.closest(".table-wrap, .code-block")) return;
    if (isBlockElement(event.target)) {
      this.keyOnBlock(event, event.target);
      return;
    }
    const selected = this.selected();
    const caret = selected?.collapsed ? selected.to : undefined;
    if (caret && this.editable) {
      if (event.key === "Tab" && isListKind(this.lines[caret.line]!.kind)) {
        event.preventDefault();
        const changed = indentLine(this.lines, caret.line, event.shiftKey ? -1 : 1);
        if (changed) this.apply(changed);
        return;
      }
      if (event.key === "Backspace" && caret.at === 0) {
        event.preventDefault();
        this.back(caret.line);
        return;
      }
    }
    const command = event.metaKey || event.ctrlKey;
    if (command && !event.altKey) this.command(event, selected);
    else if (caret && !command && !event.altKey && !event.shiftKey) this.leave(event, caret.line);
  }

  /** What a key does while the command key is down. */
  private command(event: KeyboardEvent, selected?: Selected): void {
    const { shiftKey: shift } = event;
    const does = (): (() => void) | undefined => {
      switch (event.key.toLowerCase()) {
        case "b":
          return () => this.applyInline("bold");
        case "i":
          return () => this.applyInline("italic");
        case "e":
          return () => this.applyInline("code");
        case "x":
          return shift ? () => this.applyInline("strike") : undefined;
        case "z":
          return () => (shift ? this.redo(true) : this.undo(true));
        case "y":
          return event.metaKey ? undefined : () => this.redo(true);
        case "enter":
          return selected && this.tasks ? () => this.toggle(selected.to.line) : undefined;
        case "c":
          return selected?.collapsed ? () => this.hooks.copied(selected.to.line) : undefined;
      }
      return undefined;
    };
    const run = does();
    if (!run) return;
    event.preventDefault();
    run();
  }

  private leave(event: KeyboardEvent, line: number): void {
    const by = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
    const next = this.lines[line + by];
    if (!by || !next || isTextLine(next)) return;
    const sel = getSelection();
    const caret = sel?.rangeCount ? sel.getRangeAt(0).getClientRects()[0] : undefined;
    const box = this.lineAt(line)?.getBoundingClientRect();
    if (caret && box) {
      const room = by > 0 ? box.bottom - caret.bottom : caret.top - box.top;
      if (room > caret.height / 2) return;
    }
    event.preventDefault();
    this.put({ line: line + by, at: 0 });
  }

  private keyOnBlock(event: KeyboardEvent, block: HTMLElement): void {
    const line = this.lineOf(block);
    if (line < 0 || !this.editable) return;
    if (event.metaKey || event.ctrlKey) {
      this.command(event);
      return;
    }
    const by = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
    if (event.altKey || (by && !this.lines[line + by])) return;
    if (by) this.leaveBlock(block, by);
    else if (event.key === "Enter") this.apply(split(this.lines, { line, at: 0 }));
    else if (event.key !== "Backspace" && event.key !== "Delete") return;
    else if (this.chosen && this.chosen.id === block.dataset.ink) this.discard();
    else this.remove(block);
    event.preventDefault();
  }

  private writeOn(y: number): void {
    const { lines } = this.page;
    if (!this.canType) return;
    if (this.writing.ink.strokes.length) {
      const step = Number.parseFloat(getComputedStyle(this.root).lineHeight);
      const below = Math.max(0, y - this.rest.getBoundingClientRect().top);
      const rows = Math.min(512, 1 + Math.floor(below / step));
      const extended = [...lines, ...Array<Line>(rows).fill(BLANK)];
      this.apply({ lines: extended, caret: { line: extended.length - 1, at: 0 } });
    } else if (!isTextLine(lines.at(-1) ?? BLANK)) {
      this.apply(split(lines, { line: lines.length - 1, at: 0 }));
    } else {
      this.focusEnd();
    }
  }

  private hold(event: TouchEvent): void {
    if (this.marks?.controls(event.target)) return;
    const moving = this.marks?.holds(event.target);
    if (!moving && !this.surface(event.target)) return;
    const pencil = [...event.changedTouches].some(
      (touch) => "touchType" in touch && touch.touchType === "stylus",
    );
    if ((pencil || this.drawWithPointer || this.gesture || moving) && event.cancelable)
      event.preventDefault();
  }

  private surface(target: EventTarget | null): HTMLElement | undefined {
    if (this.input === "keyboard") return;
    if (target === this.rest || target === this.root) return this.writing.layer;
    if (!(target instanceof Element) || !this.root.contains(target)) return;
    if (target.closest("button, .file-img-bar")) return;
    if (target.closest(".text")) return this.writing.layer;
    return target.closest<HTMLElement>(".ln[data-ink]") ?? undefined;
  }

  private startDrawing(element: HTMLElement) {
    const id = element.dataset.ink;
    const svg = inkSheet(element);
    if (!id || !svg) return;
    this.fill(element);
    const ink = this.visibleInk(id) ?? { height: svg.viewBox.baseVal.height, strokes: [] };
    return { id, ink, element, svg };
  }

  private pencil(down: PointerEvent): void {
    const surface = this.surface(down.target);
    const allowed = down.pointerType === "pen" || (this.drawWithPointer && down.button === 0);
    if (!surface || !allowed || !this.editable) return;
    if (this.marks?.holds(down.target)) return;
    const erasing = erases(down) || this.doing === "eraser";
    const lasso = this.doing === "lasso" && !erasing;
    const shaping = this.doing === "shape" && !erasing;
    const monoline = this.doing !== "pen";
    down.preventDefault();
    getSelection()?.removeAllRanges();
    if (this.gesture) return;
    this.unchoose();
    document.documentElement.dataset.drawing = "";
    const finishDrawing = () => {
      delete document.documentElement.dataset.drawing;
    };
    const before = this.now();
    const drawing = this.startDrawing(surface);
    if (!drawing) {
      finishDrawing();
      return;
    }
    this.hooks.held(true);
    const { id, element, ink } = drawing;
    let over = false;
    const cancel = lasso
      ? loop(down, element, ink, (strokes) => {
          over = true;
          this.gesture = undefined;
          finishDrawing();
          this.choose(id, strokes);
          this.free();
        })
      : shaping
        ? captureShape(down, element, ink, this.nib, this.shapeKind, (drawn) => {
            over = true;
            this.gesture = undefined;
            finishDrawing();
            this.lifted(id, ink, drawn, before);
          })
        : capture(
            down,
            element,
            ink,
            erasing ? undefined : this.nib,
            this.eraserRadius,
            (drawn) => {
              over = true;
              this.gesture = undefined;
              finishDrawing();
              this.lifted(id, ink, drawn, before);
            },
            monoline,
            this.input === "handwriting" ? "handwriting" : "drawing",
          );
    if (!over) {
      this.gesture = {
        cancel: () => {
          finishDrawing();
          cancel();
        },
      };
    } else {
      finishDrawing();
    }
  }

  private abandon(): void {
    const { gesture } = this;
    if (!gesture) return;
    this.gesture = undefined;
    gesture.cancel();
    this.free();
  }

  private lifted(id: string, from: Ink, drawn: Ink | undefined, before: Moment): void {
    if (this.doing === "eraser" && drawn && drawn.strokes.length < from.strokes.length)
      this.hooks.erased();
    this.drew(id, drawn, before);
    this.free();
  }

  private drew(id: string, drawn: Ink | undefined, before: Moment): void {
    if (!drawn) return;
    const overlay = id === PAGE || id.startsWith("file:");
    if (overlay || drawn.strokes.length || drawn.sketch) {
      const ink = id === PAGE ? this.writing.commit(drawn) : drawn;
      const inks = { ...this.inks, [id]: ink };
      if (overlay && !ink.strokes.length && !ink.paper) delete inks[id];
      this.page = { ...this.page, inks };
      if (id !== PAGE) {
        const element = this.surfaceFor(id);
        if (element) this.fill(element);
        const svg = element && inkSheet(element);
        if (svg) redraw(svg, ink);
        if (!overlay && ink.height !== before.page.inks[id]?.height) this.layoutWriting();
      }
      this.mark();
    } else {
      const line = this.lines.findIndex((other) => drawingId(other) === id);
      if (line < 0) return;
      const lines = this.lines.toSpliced(line, 1);
      const caret = this.typing();
      this.replaceLines(lines);
      this.render();
      if (caret) this.put({ line: caret.line - (caret.line > line ? 1 : 0), at: caret.at }, false);
    }
    if (unchanged(before.page, this.page, id)) return;
    this.typedAt = 0;
    this.remember(before);
    this.hooks.changed();
  }

  private choose(id: string, strokes: readonly number[]): void {
    this.chosen = strokes.length ? { id, strokes: new Set(strokes) } : undefined;
    this.mark();
    if (!this.chosen) return;
    getSelection()?.removeAllRanges();
    this.surfaceFor(id)?.focus({ preventScroll: true });
  }

  private mark(): void {
    this.marks?.clear();
    this.marks = undefined;
    this.writing.pinned = undefined;
    const { chosen } = this;
    if (!chosen) return;
    const element = this.surfaceFor(chosen.id);
    const ink = this.visibleInk(chosen.id);
    const strokes = new Set(
      ink?.strokes.filter((stroke) => chosen.strokes.has(stroke.id)).map((stroke) => stroke.id),
    );
    if (!element || element.dataset.ink !== chosen.id || !ink || !strokes.size) {
      this.chosen = undefined;
      return;
    }
    this.chosen = { id: chosen.id, strokes };
    if (chosen.id === PAGE) this.writing.pinned = strokes;
    this.fill(element);
    this.marks = new Chosen(element, ink, strokes, {
      moved: (dx, dy) => this.shift(dx, dy),
      duplicate: () => this.duplicate(),
      save: this.hooks.saveInk,
      removed: () => this.discard(),
    });
  }

  private shift(dx: number, dy: number): void {
    const { chosen } = this;
    const ink = chosen && this.visibleInk(chosen.id);
    if (!chosen || !ink) return;
    const bounds = boundsOf(ink.strokes.filter((stroke) => chosen.strokes.has(stroke.id)));
    if (!bounds) return;
    const x = Math.min(Math.max(dx, Math.min(0, -bounds.left)), Math.max(0, WIDE - bounds.right));
    const bottom = chosen.id.startsWith("file:") ? ink.height : Infinity;
    const y = Math.min(Math.max(dy, Math.min(0, -bounds.top)), Math.max(0, bottom - bounds.bottom));
    if (!Math.round(x) && !Math.round(y)) {
      this.mark();
      return;
    }
    const kept: number[] = [];
    const strokes = ink.strokes.map((stroke) => {
      if (!chosen.strokes.has(stroke.id)) return stroke;
      const moved = shifted(stroke, x, y, strokeId());
      kept.push(moved.id);
      return moved;
    });
    this.edit(chosen.id, strokes, kept);
  }

  private edit(id: string, strokes: readonly Stroke[], kept: readonly number[]): void {
    const ink = this.visibleInk(id);
    if (!ink || !this.editable) return;
    const before = this.now();
    this.chosen = kept.length ? { id, strokes: new Set(kept) } : undefined;
    const height = id.startsWith("file:")
      ? ink.height
      : Math.max(ink.height, tall(lowest(strokes)));
    this.drew(id, { ...ink, height, strokes: [...strokes] }, before);
  }
}
