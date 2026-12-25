import type { Body, FileMeta, Kind, Paper } from "@notes/contract";
import { type BlockHooks, Blocks } from "./blocks";
import { Caret, type Selected } from "./caret";
import { arrange, leave, make } from "./dom";
import { NEW_DRAWING } from "./drawing";
import { Hand, type HandHooks } from "./hand";
import { PAGE, sameSketch, WIDE } from "./ink";
import { renderInline } from "./inline";
import {
  BLANK,
  insertBlock,
  isTextLine,
  type Line,
  type LineKind,
  nearest,
  type Place,
  parse,
  print,
  setLineKind,
  split,
  toggled,
  words,
} from "./lines";
import { alike, canonicalPage, type Inks, type Page } from "./page";
import type { Sketch } from "./pencil";
import { printTable } from "./table";
import type { InlineFormat, InsertAction } from "./toolbar";
import { Typing, type TypingHooks } from "./typing";
import { reanchor, Writing } from "./writing";

type Input = "mixed" | "handwriting" | "keyboard";

interface Hooks extends BlockHooks, HandHooks, TypingHooks {
  changed(): void;
  /** Whether a stroke or a word is under way, which nothing from elsewhere may interrupt. */
  held(on: boolean): void;
  linkClicked(url: string): void;
  selectionChanged(): void;
  slashChanged(query: string | undefined, anchor: DOMRect | undefined): void;
}

/** What a page is, beside what stands on it. */
interface Look {
  readonly name: string;
  readonly kind: Kind | "days";
  /** What stands there while the page is empty. */
  readonly hint: string;
  readonly writable: boolean;
  /** The day that a printed paper on it is for. */
  readonly day: string;
}

/** What an agent answered, with what it drew. */
interface Section {
  readonly by: string;
  readonly text: string;
  readonly sketch?: Sketch | undefined;
  readonly file?: { readonly id: string; readonly meta: FileMeta } | undefined;
}

interface Turn extends Partial<Page> {
  readonly lines: readonly Line[];
  readonly caret?: Place | undefined;
}

export interface Moment {
  readonly page: Page;
  readonly caret: Place | undefined;
}

const MOST_UNDO = 200;
const INLINE_SYNTAX = /(\*\*|~~|`|\*[^*\s]|https?:\/\/|\[[^\]]+\]\(http)/;

/** One page of the notebook as the person sees and changes it. */
export class Editor {
  readonly root = make("div", "lines");
  readonly rest = make("div", "rest");
  readonly writing = new Writing(this.root, this.rest);
  readonly caret = new Caret(this);
  readonly blocks: Blocks;
  readonly hand: Hand;
  readonly typing: Typing;
  private look: Look = { name: "", kind: "notes", hint: "", writable: false, day: "" };
  private searchQuery = "";
  private readonly hooks: Hooks;
  /** The name of the page that shows. */
  leaf = "";
  page: Page = { lines: [BLANK], inks: {}, files: {} };
  private printed: { readonly lines: readonly Line[]; readonly text: string } | undefined;
  /** What shows each line. A table is one element for all of its lines. */
  elements: HTMLElement[] = [];
  private past: Moment[] = [];
  private future: Moment[] = [];
  activeLine = -1;
  scroller: HTMLElement | undefined;
  private accepting: Input = "mixed";

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.setAttribute("role", "group");
    this.blocks = new Blocks(this, hooks);
    this.hand = new Hand(this, hooks);
    this.typing = new Typing(this, hooks);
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

    this.rest.addEventListener("click", (event) => {
      if (event.pointerType !== "pen" && !this.hand.drawWithPointer) this.writeOn(event.clientY);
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

  get files(): Page["files"] {
    return this.page.files;
  }

  get writable(): boolean {
    return this.look.writable;
  }

  /** On a page of prompts, brackets are only brackets. */
  get tasks(): boolean {
    return this.look.kind !== "copy";
  }

  get input(): Input {
    return this.accepting;
  }

  set input(input: Input) {
    this.accepting = input;
    this.hand.drop();
    if (input === "handwriting") {
      leave(this.root);
      const selection = getSelection();
      if (selection?.anchorNode && this.root.contains(selection.anchorNode))
        selection.removeAllRanges();
      this.activeLine = -1;
    }
    this.render();
  }

  get canType(): boolean {
    return this.writable && this.input !== "handwriting";
  }

  get canUndo(): boolean {
    return this.writable && this.past.length > 0;
  }

  get canRedo(): boolean {
    return this.writable && this.future.length > 0;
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
      const fresh = this.blocks.fileBlock(id);
      this.blocks.forget(old);
      old.replaceWith(fresh);
      this.elements[at] = fresh;
      if (this.hand.holds(old.dataset.ink)) this.hand.mark();
    }
    this.hooks.surfacesChanged();
  }

  activeKind(): LineKind | undefined {
    const line = this.caret.lineInHand();
    return line === undefined ? undefined : this.lines[line]?.kind;
  }

  applyInline(fmt: InlineFormat): void {
    if (!this.writable) return;
    const sel = this.caret.selected();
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
    if (!this.writable) return;
    const sel = this.caret.selected();
    const index = sel?.to.line ?? this.caret.lineInHand() ?? Math.max(0, this.lines.length - 1);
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
      const cells = Array.from({ length: 3 }, () => ["", "", ""]);
      const rows = printTable(cells).map((text): Line => ({ kind: "table", text }));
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
    if (this.writable) this.insertDrawing(this.lines, this.caret.lineInHand(), sketch);
  }

  artworkTarget(): string | undefined {
    const line = this.lines[this.caret.current() ?? -1];
    if (line) return line.kind === "ink" ? line.text : undefined;
    const view = this.scroller?.getBoundingClientRect();
    return view && this.blocks.drawingIn(view);
  }

  illustrate(id: string, sketch: Sketch | undefined): void {
    const ink = this.inks[id];
    if (!this.writable || !ink || this.hand.busy) return;
    const height = Math.max(ink.height, sketch?.height ?? 0);
    if (height === ink.height && sameSketch(ink.sketch, sketch?.paths)) return;
    const { sketch: _old, ...paper } = ink;
    const next = sketch ? { ...paper, height, sketch: sketch.paths } : paper;
    this.apply({ lines: this.lines, inks: { ...this.inks, [id]: next } });
  }

  setPaper(paper: Paper | undefined): void {
    if (!this.writable || this.activePaper() === paper) return;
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

  layoutWriting(): void {
    this.writing.template(this.activePaper(), this.look.day);
    this.writing.show(this.inks[PAGE], this.lines, this.elements);
  }

  replaceLines(lines: readonly Line[], inks = this.inks, files = this.files): void {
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
    if (!this.writable) return;
    const at = surface
      ? this.lines.findIndex((line) => line.kind === "ink" && line.text === surface)
      : (this.caret.lineInHand() ?? this.lines.length - 1);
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

  /** Adds an answer below all that is on the page, also the handwriting, as one step. */
  append({ by, text, sketch, file }: Section): void {
    if (!this.writable || this.hand.busy) return;
    const covered = Math.max(0, this.writing.bottomPx - this.root.offsetHeight);
    const written = covered > 0 || this.lines.some((line) => !isTextLine(line) || line.text.trim());
    const lineHeight = Number.parseFloat(getComputedStyle(this.root).lineHeight);
    const space = Array<Line>(1 + Math.ceil(covered / lineHeight)).fill(BLANK);
    const lines: Line[] = written ? [...this.lines, ...space, { kind: "hr", text: "" }] : [];
    const start = lines.length;
    lines.push({ kind: "h3", text: by }, ...(text ? parse(text, this.tasks) : []));
    let { inks, files } = this;
    if (sketch) {
      const id = crypto.randomUUID().slice(0, 8);
      const height = Math.max(sketch.height, NEW_DRAWING);
      lines.push({ kind: "ink", text: id });
      inks = { ...inks, [id]: { height, strokes: [], sketch: sketch.paths } };
    }
    if (file) {
      lines.push({ kind: "file", text: file.id });
      files = { ...files, [file.id]: file.meta };
    }
    this.apply({ lines: [...lines, BLANK], inks, files });
    this.lineAt(start)?.scrollIntoView({ block: "nearest" });
  }

  /** Shows a page. The one that shows already keeps the caret, and what is under way. */
  show(leaf: string, body: Body, look: Look): void {
    const again = leaf === this.leaf;
    if (!again) this.finish();
    const locks = look.writable !== this.writable;
    this.look = look;
    this.root.dataset.kind = look.kind;
    this.root.style.setProperty("--hint", JSON.stringify(look.hint));
    for (const part of [this.root, ...this.root.querySelectorAll(":scope > .text")])
      part.setAttribute("aria-label", look.name);
    const clean = canonicalPage(parse(body.text, this.tasks), body.ink, body.files);
    const kept = this.hand.busy || this.typing.composes || alike(clean, this.page);
    if (again && !locks && kept) return;
    if (locks) this.hand.drop();
    const caret = again ? this.caret.selected()?.to : undefined;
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
    this.caret.put({ line: at, at: Math.min(caret.at, clean.lines[at]?.text.length ?? 0) });
  }

  /** Ends what is under way, while the page that it is for still shows. */
  finish(): void {
    this.hand.abandon();
    leave(this.root);
    if (this.typing.composes) this.typing.composed();
  }

  changed(): void {
    this.hooks.changed();
  }

  hold(): void {
    this.hooks.held(true);
  }

  /** What came from elsewhere can show once the work at hand is on the page. */
  free(): void {
    queueMicrotask(() => {
      if (!this.hand.busy && !this.typing.composes) this.hooks.held(false);
    });
  }

  focusEnd(): void {
    const last = this.lines.findLastIndex(isTextLine);
    if (last >= 0) this.caret.put({ line: last, at: this.lines[last]?.text.length ?? 0 });
  }

  focusStart(): void {
    const first = this.lines.findIndex(isTextLine);
    if (first >= 0) this.caret.put({ line: first, at: 0 });
  }

  toggle(line: number): void {
    if (!this.writable || !this.tasks || !this.lines[line]) return;
    const focused = this.root.contains(document.activeElement);
    const caret = focused ? (this.caret.selected()?.to ?? { line, at: 0 }) : undefined;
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
    this.caret.clampCaretIntoLine();
    const sel = this.caret.selected();
    if (sel?.collapsed) this.setActiveLine(sel.to.line);
    this.checkSlash(sel);
    this.hooks.selectionChanged();
  }

  setActiveLine(next: number): void {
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
    const at = drawn ? this.caret.selected()?.to : undefined;
    this.dressLine(el, line, raw);
    if (at?.line === index && !el.dataset.preview && document.activeElement?.contains(el))
      this.caret.put({ line: index, at: Math.min(at.at, line.text.length) }, false);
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

  checkSlash(sel: Selected | undefined): void {
    const line = sel?.collapsed && this.canType ? this.lines[sel.to.line] : undefined;
    const asks = line?.kind === "text" && line.text.startsWith("/") && !line.text.includes(" ");
    if (!sel || !line || !asks) this.hooks.slashChanged(undefined, undefined);
    else
      this.hooks.slashChanged(
        line.text.slice(1),
        this.lineAt(sel.to.line)?.getBoundingClientRect(),
      );
  }

  render(): void {
    this.hand.abandon();
    this.typing.disarm();
    const { lines } = this.page;
    const runs = [...this.root.querySelectorAll<HTMLElement>(":scope > .text")];
    const drawings = this.blocks.start();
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
      const block = this.blocks.block(line, rows, drawings);
      children.push(block);
      elements.push(...rows.map(() => block));
    }

    this.elements = elements;
    arrange(this.root, children);
    this.layoutWriting();
    this.blocks.end();
    this.hand.mark();
  }

  private run(): HTMLElement {
    const run = document.createElement("div");
    run.className = "text";
    run.setAttribute("role", "textbox");
    run.setAttribute("aria-multiline", "true");
    run.setAttribute("aria-label", this.look.name);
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

  /** Gives a block other lines, while its element stays as it is. */
  rewrite(block: HTMLElement, lines: readonly Line[], step = false): void {
    const from = this.lineOf(block);
    if (from < 0) return;
    const count = this.elements.lastIndexOf(block) + 1 - from;
    if (step || lines.length !== count) this.remember();
    this.replaceLines(this.lines.toSpliced(from, count, ...lines));
    this.elements.splice(from, count, ...lines.map(() => block));
    this.layoutWriting();
    this.hooks.changed();
  }

  remove(block: HTMLElement): void {
    const from = this.lineOf(block);
    if (from < 0 || !this.writable) return;
    const lines = this.lines.toSpliced(from, this.elements.lastIndexOf(block) + 1 - from);
    const line = lines.findLastIndex((other, at) => at < from && isTextLine(other));
    this.apply({
      lines: lines.length ? lines : [BLANK],
      caret: { line: Math.max(0, line), at: lines[line]?.text.length ?? 0 },
    });
  }

  leaveBlock(block: HTMLElement, by: -1 | 1): void {
    const from = this.lineOf(block);
    if (from < 0) return;
    const line = by < 0 ? Math.max(0, from - 1) : this.elements.lastIndexOf(block) + 1;
    if (line < this.lines.length)
      this.caret.put({ line, at: by < 0 ? this.lines[line]!.text.length : 0 });
    else this.apply({ lines: [...this.lines, BLANK], caret: { line, at: 0 } });
  }

  now(): Moment {
    const line = this.caret.current();
    return {
      page: this.page,
      caret: this.caret.selected()?.to ?? (line === undefined ? undefined : { line, at: 0 }),
    };
  }

  remember(moment = this.now()): void {
    this.past.push(moment);
    if (this.past.length > MOST_UNDO) this.past.shift();
    this.future = [];
  }

  /** Makes another page of this one, in one step for undo. Without a caret the focus stays where it is. */
  apply({ lines, caret, inks, files }: Turn, reveal = true): void {
    this.remember();
    this.typing.pause();
    this.replaceLines(lines, inks, files);
    this.activeLine = caret?.line ?? -1;
    this.render();
    if (caret) this.caret.put(caret, reveal);
    this.hooks.changed();
  }

  private step(from: Moment[], to: Moment[], focus: boolean): void {
    if (!this.writable) return;
    const moment = from.pop();
    if (!moment) return;
    const here = this.now();
    to.push(here);
    this.page = moment.page;
    this.activeLine = moment.caret?.line ?? -1;
    this.render();
    const caret = moment.caret ?? here.caret;
    if (focus && caret)
      this.caret.put({ line: Math.min(caret.line, this.lines.length - 1), at: caret.at });
    this.hooks.changed();
  }

  focusCode(line: number): void {
    requestAnimationFrame(() =>
      this.lineAt(line)?.querySelector<HTMLElement>(".code-body")?.focus(),
    );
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
}
