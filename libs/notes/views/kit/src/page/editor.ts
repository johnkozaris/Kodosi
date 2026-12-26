import type { Body, Kind, Paper } from "@notes/contract";
import { isImageMime } from "../book/attachments";
import { arrange, leave, make } from "../dom";
import { Hand, type HandHooks } from "../ink/hand";
import { PAGE, WIDE } from "../ink/ink";
import { Lasso, type LassoHooks } from "../ink/lasso";
import { Soon } from "../time";
import { type BlockHooks, Blocks } from "./blocks";
import { Caret, type Selected } from "./caret";
import { renderInline } from "./inline";
import { Inserts } from "./inserts";
import {
  BLANK,
  isTextLine,
  type Line,
  type LineKind,
  nearest,
  type Place,
  parse,
  print,
  split,
  toggled,
  words,
} from "./lines";
import { PagePad } from "./pad";
import { alike, answered, canonicalPage, type Inks, type Page, sameLine } from "./page";
import { Typing, type TypingHooks, tidy } from "./typing";
import { reanchor, Writing } from "./writing";

type Input = "mixed" | "handwriting" | "keyboard";

interface Hooks extends BlockHooks, HandHooks, LassoHooks, TypingHooks {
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

interface Turn extends Partial<Page> {
  readonly lines: readonly Line[];
  readonly caret?: Place | undefined;
}

export interface Moment {
  readonly page: Page;
  readonly caret: Place | undefined;
}

const MOST_UNDO = 200;
/** How long a pen lies still when the person is done, and not only between two words. */
const RESTS = 2000;
const INLINE_SYNTAX = /(\*\*|~~|`|\*[^*\s]|https?:\/\/|\[[^\]]+\]\(http)/;

/** One page of the notebook as the person sees and changes it. */
export class Editor {
  readonly root = make("div", "lines");
  readonly rest = make("div", "rest");
  readonly writing = new Writing(this.root, this.rest, () => this.lasso.mark());
  readonly caret = new Caret(this);
  readonly blocks: Blocks;
  readonly pad = new PagePad(this);
  readonly lasso: Lasso;
  readonly hand: Hand;
  readonly typing: Typing;
  readonly inserts = new Inserts(this);
  private look: Look = { name: "", kind: "notes", hint: "", writable: false, day: "" };
  private searchQuery = "";
  private readonly hooks: Hooks;
  /** The name of the page that shows. */
  leaf = "";
  page: Page = { lines: [BLANK], inks: {}, files: {} };
  private printed: { readonly lines: readonly Line[]; readonly text: string } | undefined;
  /** What shows each line. A table is one element for all of its lines. */
  elements: HTMLElement[] = [];
  /** The line that an element was drawn for. */
  private readonly drawn = new WeakMap<HTMLElement, Line>();
  private past: Moment[] = [];
  private future: Moment[] = [];
  activeLine = -1;
  scroller: HTMLElement | undefined;
  private accepting: Input = "mixed";
  private penned = false;
  private readonly resting = new Soon(() => this.letGo());

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.setAttribute("role", "group");
    this.blocks = new Blocks(this, hooks);
    this.lasso = new Lasso(this.pad, hooks);
    this.hand = new Hand(this.pad, hooks, this.lasso);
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

  /** The page scrolls in this element. */
  watch(scroller: HTMLElement): void {
    this.scroller = scroller;
    this.writing.watch(scroller);
    this.hand.watch(scroller);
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

  /** Whether the page shows more than words: handwriting, sketches or pictures. */
  get pictured(): boolean {
    const { inks, files } = this.page;
    return (
      Object.values(inks).some(({ strokes, sketch }) => strokes.length > 0 || sketch) ||
      Object.values(files).some(({ mime, name }) => isImageMime(mime, name))
    );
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
    this.lasso.drop();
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

  undo(): void {
    this.step(this.past, this.future);
  }

  redo(): void {
    this.step(this.future, this.past);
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
      if (this.lasso.holds(old.dataset.ink)) this.lasso.mark();
    }
    this.hooks.surfacesChanged();
  }

  activeKind(): LineKind | undefined {
    const line = this.caret.lineInHand();
    return line === undefined ? undefined : this.lines[line]?.kind;
  }

  /** A page for a pen has dots until the person picks another paper. */
  get paper(): Paper {
    const ink = this.inks[PAGE];
    return ink?.paper ?? (this.penned || ink?.strokes.length ? "dots" : "blank");
  }

  set paper(paper: Paper) {
    if (!this.writable || this.inks[PAGE]?.paper === paper) return;
    this.remember();
    const strokes = this.inks[PAGE]?.strokes ?? [];
    this.page = {
      ...this.page,
      inks: { ...this.inks, [PAGE]: { height: WIDE, strokes, paper } },
    };
    this.layoutWriting();
    this.hooks.changed();
  }

  /** Whether pens lie beside the page. */
  set pens(out: boolean) {
    this.penned = out;
    this.writing.template(this.paper, this.look.day);
  }

  layoutWriting(): void {
    this.writing.template(this.paper, this.look.day);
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
    if (locks) this.lasso.drop();
    // What a person selected stays selected when they put the keyboard away.
    const writes = again && this.root.contains(document.activeElement);
    const selected = writes ? this.caret.selected() : undefined;
    const caret = selected?.to;
    // Nothing above an answer moves when it comes or goes, so what the person does there goes on.
    if (again && !locks && answered(clean, this.page) && (caret?.line ?? 0) < clean.lines.length) {
      this.remember();
      this.typing.pause();
      const above = Math.min(clean.lines.length, this.lines.length);
      this.page = clean;
      this.render(above);
      return;
    }
    const held = caret && this.elements[caret.line];
    this.leaf = leaf;
    this.page = clean;
    [this.past, this.future] = [[], []];
    this.activeLine = Math.min(caret?.line ?? -1, clean.lines.length - 1);
    this.render(0, held);
    if (!caret) return;
    const { activeLine: line } = this;
    if (selected?.collapsed && this.elements[line] === held) this.caret.reveal();
    else this.caret.put({ line, at: Math.min(caret.at, clean.lines[line]?.text.length ?? 0) });
  }

  /** What the last answer has on the page, from its first block to its last. */
  private get answer(): readonly [Element, Element] | undefined {
    const space = [...this.root.querySelectorAll(":scope > .space")].at(-1);
    const first = space ? space.nextElementSibling : this.root.firstElementChild;
    return first ? [first, this.root.lastElementChild!] : undefined;
  }

  /** Whether the person sees where the last answer begins. */
  get answerShows(): boolean {
    const { answer, scroller } = this;
    if (!answer || !scroller) return false;
    const view = scroller.getBoundingClientRect();
    const { top } = answer[0].getBoundingClientRect();
    const padding = Number.parseFloat(getComputedStyle(scroller).scrollPaddingBottom) || 0;
    return top >= view.top && top < view.bottom - padding;
  }

  /** Brings the last answer into view, and its beginning if not all of it fits. */
  showAnswer(): void {
    for (const block of this.answer?.toReversed() ?? []) block.scrollIntoView({ block: "nearest" });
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

  /** What came from elsewhere can show once the hand rests. An answer does not come between two words of ink. */
  free(): void {
    this.resting.in(RESTS, Infinity);
  }

  /** The hand rests, or the person wants to see at once what becomes of the page. */
  letGo(): void {
    if (this.hand.busy) return;
    this.typing.rest();
    this.hooks.held(false);
  }

  /** Goes on below everything, also the handwriting. */
  writeBelow(): void {
    const lines = this.inserts.cleared();
    if (lines === this.lines) this.focusEnd();
    else this.apply({ lines: [...lines, BLANK], caret: { line: lines.length, at: 0 } });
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
    this.drawn.set(element, line);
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

  /** Whether an element shows this line. A person types into it, so it can hold other words by now. */
  private shows(element: HTMLElement | undefined, line: Line): boolean {
    const drawn = element && this.drawn.get(element);
    if (line.kind === "file") return element?.dataset.file === line.text;
    if (!drawn) return !isTextLine(line);
    if (element.dataset.preview === "true") return sameLine(drawn, line);
    return (
      tidy(element) &&
      element.textContent === line.text &&
      sameLine({ ...drawn, text: line.text }, line)
    );
  }

  /** What stays, by line: all above the first change, all below the last one, and what is held if its line is still there. */
  private kept(held: HTMLElement | undefined): readonly (HTMLElement | undefined)[] {
    const { elements, lines } = this;
    const shift = elements.length - lines.length;
    let head = 0;
    while (head < lines.length && this.shows(elements[head], lines[head]!)) head++;
    let tail = lines.length;
    while (
      tail > head + Math.max(0, -shift) &&
      this.shows(elements[tail - 1 + shift], lines[tail - 1]!)
    )
      tail--;
    const kept = lines.map((_, at) =>
      at < head ? elements[at] : at >= tail ? elements[at + shift] : undefined,
    );
    if (held && !kept.includes(held)) {
      const at = elements.indexOf(held) - head;
      const near = nearest(lines.slice(head, tail), (line) => this.shows(held, line), at);
      if (near >= 0) kept[head + near] = held;
    }
    return kept;
  }

  /**
   * Draws the page. The blocks above a line stay as they are, if somebody says that they did not change. The caret stays
   * in the element that is held, so that the keyboard can go on with its word there.
   */
  render(from = 0, held?: HTMLElement): void {
    this.hand.abandon();
    this.typing.disarm();
    const { lines } = this.page;
    const kept = this.kept(held);
    const line = held ? kept.indexOf(held) : -1;
    if (line >= 0) this.activeLine = line;
    const own = line >= 0 ? held?.parentElement : undefined;
    const runs = [...this.root.querySelectorAll<HTMLElement>(":scope > .text")].filter(
      (run) => run !== own,
    );
    const drawings = this.blocks.start();
    const children: HTMLElement[] = [];
    const elements: HTMLElement[] = [];
    let run: HTMLElement[] | undefined;
    const endRun = () => {
      if (!run) return;
      const text = own && run.includes(held!) ? own : (runs.shift() ?? this.run());
      text.contentEditable = String(this.canType);
      arrange(text, run);
      children.push(text);
      run = undefined;
    };
    while (elements.length < lines.length) {
      const at = elements.length;
      const line = lines[at]!;
      if (isTextLine(line)) {
        const element = this.element(line, at, kept[at]);
        (run ??= []).push(element);
        elements.push(element);
        continue;
      }
      endRun();
      const rows = [line.text];
      while (line.kind === "table" && lines[elements.length + rows.length]?.kind === "table")
        rows.push(lines[elements.length + rows.length]!.text);
      const stays = at < from && line.kind !== "ink";
      const block = stays ? this.elements[at]! : this.blocks.block(line, rows, drawings, kept[at]);
      children.push(block);
      elements.push(...rows.map(() => block));
    }

    endRun();
    this.elements = elements;
    arrange(this.root, children);
    this.layoutWriting();
    this.blocks.end();
    this.lasso.mark();
  }

  private run(): HTMLElement {
    const run = document.createElement("div");
    run.className = "text";
    run.setAttribute("role", "textbox");
    run.setAttribute("aria-multiline", "true");
    run.setAttribute("aria-label", this.look.name);
    return run;
  }

  private element(line: Line, index: number, kept: HTMLElement | undefined): HTMLElement {
    const raw = index === this.activeLine;
    if (kept) {
      const preview = !raw && this.isRich(line);
      if (preview !== (kept.dataset.preview === "true")) this.dressLine(kept, line, raw);
      return kept;
    }
    const element = document.createElement("div");
    element.className = "ln";
    this.mark(element, line);
    this.dressLine(element, line, raw);
    return element;
  }

  /** Gives an element the look of its line. */
  mark({ dataset }: HTMLElement, { kind, indent, ordinal = 1 }: Line): void {
    dataset.kind = kind;
    if (indent) dataset.indent = String(indent);
    else delete dataset.indent;
    if (kind === "ol") dataset.ordinal = String(ordinal);
    else delete dataset.ordinal;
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

  /** The next line in one direction that the caret can be on. */
  beside(line: number, by: -1 | 1): number {
    const next = line + by;
    return this.lines[next]?.kind === "space" ? next + by : next;
  }

  leaveBlock(block: HTMLElement, by: -1 | 1): void {
    const from = this.lineOf(block);
    if (from < 0) return;
    const last = by < 0 ? from : this.elements.lastIndexOf(block);
    const line = Math.max(0, this.beside(last, by));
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

  private step(from: Moment[], to: Moment[]): void {
    if (!this.writable) return;
    // A word that was composed and stayed as it was is no step.
    let moment = from.pop();
    while (moment && alike(moment.page, this.page)) moment = from.pop();
    if (!moment) return;
    const here = this.now();
    const writes = this.root.contains(document.activeElement);
    to.push(here);
    this.page = moment.page;
    this.activeLine = moment.caret?.line ?? -1;
    this.render();
    const caret = moment.caret ?? here.caret;
    if (writes && caret)
      this.caret.put({ line: Math.min(caret.line, this.lines.length - 1), at: caret.at });
    this.hooks.changed();
  }

  focusCode(line: number): void {
    this.lineAt(line)?.querySelector<HTMLElement>(".code-body")?.focus();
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
