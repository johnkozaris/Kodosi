import { MOST_PAGES, type PageEntry } from "@notes/contract";
import { say } from "@notes/words";
import type { Head } from "./bars/head";
import type { Said } from "./bars/said";
import type { EditorChrome } from "./bars/toolbar";
import type { Toolbox } from "./bars/toolbox";
import type { Week } from "./bars/week";
import type { Book } from "./book/book";
import { blankPage } from "./book/list";
import { dayOf, formatFullDateTime, formatShortTime } from "./dates";
import { noRoom } from "./incoming";
import type { Layout } from "./layout";
import type { Editor } from "./page/editor";
import { countWords } from "./page/lines";
import type { Margin } from "./page/margin";
import type { RailMode, Sidebar } from "./sidebar/sidebar";
import { Soon } from "./time";

interface Parts {
  readonly book: Book;
  readonly editor: Editor;
  readonly said: Said;
  readonly head: Head;
  readonly margin: Margin;
  readonly sidebar: Sidebar;
  readonly chrome: EditorChrome;
  readonly week: Week;
  readonly toolbox: Toolbox;
  readonly layout: Layout;
  readonly paper: HTMLElement;
  readonly scroll: HTMLElement;
  /** Whether the person has the notes before them. */
  shown(): boolean;
  /** Another page is in front. */
  turned(): void;
  /** Something else stands on the page. */
  changed(): void;
}

const AROUND_WITHIN = 120;
const TURNS_FOR = 160;
const TURN: KeyframeAnimationOptions = {
  duration: TURNS_FOR,
  easing: "cubic-bezier(.23, 1, .32, 1)",
};

/** The page in front: which one it is, how another one takes its place, and all that says something about it. */
export class Front {
  private today = dayOf(new Date());
  private mode: RailMode = "notes";
  private lastNote = "";
  private lastDay = `day:${this.today}`;
  private openedOnce = false;
  private readonly positions = new Map<string, number>();
  private turning: Animation | undefined;
  private turnedAt = -Infinity;
  private wantsFocus = false;
  private midnight: ReturnType<typeof setTimeout> | undefined;
  private readonly around = new Soon(() => this.drawAround());
  private readonly fine = matchMedia("(pointer: fine)");
  private readonly touch = matchMedia("(pointer: coarse)");
  private readonly still = matchMedia("(prefers-reduced-motion: reduce)");
  private readonly parts: Parts;

  constructor(parts: Parts) {
    this.parts = parts;
  }

  get leaf(): string {
    return this.parts.editor.leaf;
  }

  get page(): PageEntry | undefined {
    return this.parts.book.page(this.leaf);
  }

  private get isDay(): boolean {
    return this.leaf.startsWith("day:");
  }

  private get day(): string {
    return this.isDay ? this.leaf.slice(4) : this.today;
  }

  /** Until the notebook is here, today is in front. */
  begin(): void {
    this.draw(`day:${this.today}`);
  }

  /** The notes come into view. */
  show(): void {
    const leaf = this.turnDay();
    this.parts.book.open(this.today);
    this.wantsFocus = this.fine.matches && !this.parts.layout.penFirst;
    this.parts.said.open();
    this.draw(leaf);
  }

  reopen(): void {
    if (this.parts.shown()) this.parts.book.open(this.today);
  }

  opened(): void {
    if (this.openedOnce) this.listed();
    else this.goToFirst();
    this.openedOnce = true;
  }

  listed(): void {
    if (this.isDay || this.page) this.draw();
    else this.goToFirst();
  }

  changed(leaf: string): void {
    if (leaf === this.leaf) this.draw();
    else this.drawAround();
  }

  /** The person wrote or drew something. */
  wrote(): void {
    const { book, editor } = this.parts;
    const { leaf, markdown: text, inks: ink, files } = editor;
    const typing = book.body(leaf).text !== text;
    book.edited(leaf, { text, ink, files });
    if (typing) {
      this.dress();
      this.updateMeta();
      this.parts.changed();
    }
    this.settled();
    this.around.in(AROUND_WITHIN);
  }

  /** The window is wide enough again for the list beside the page. */
  widened(): void {
    this.mode = this.isDay ? "calendar" : "notes";
    this.drawSidebar();
  }

  showList(next: RailMode): void {
    if (next === this.mode) return;
    this.mode = next;
    const { book, layout } = this.parts;
    const calendar = next === "calendar";
    const [first] = book.pages;
    if (layout.overlaySidebar || calendar === this.isDay) this.drawSidebar();
    else if (calendar) this.select(this.lastDay);
    else if (book.page(this.lastNote)) this.select(this.lastNote);
    else if (first) this.select(`page:${first.id}`);
    else this.create();
  }

  select(leaf: string, focus = false): void {
    const { leaf: left } = this;
    const { layout } = this.parts;
    if (leaf !== left) this.wantsFocus = focus && !layout.penFirst;
    if (layout.overlaySidebar) layout.setSidebarCollapsed(true);
    this.goTo(leaf);
    if (leaf !== left) this.sweep(left);
  }

  /** What the person picked. A computer goes on with the keyboard there. */
  pick(leaf: string): void {
    this.select(leaf, this.fine.matches);
  }

  goToToday(): void {
    this.select(`day:${this.today}`, true);
  }

  create(): void {
    const { sidebar, layout, head } = this.parts;
    const page = blankPage({ category: sidebar.activeCategory });
    if (!this.add(page)) return;
    this.select(`page:${page.id}`, true);
    if (!layout.penFirst) requestAnimationFrame(() => head.focusName());
  }

  async remove(leaf: string): Promise<void> {
    const { book, said, shown } = this.parts;
    // Everything that Undo brings back has to be here first.
    const whole =
      (await book.read(leaf)) && (await book.files.take(Object.keys(book.body(leaf).files)));
    const at = book.pages.findIndex((page) => `page:${page.id}` === leaf);
    if (at < 0 || !shown()) return;
    if (!whole) {
      said.tell(say("Could not load the note. Try again."));
      return;
    }
    if (leaf === this.leaf) {
      const next = book.pages[at + 1] ?? book.pages[at - 1];
      this.goTo(next ? `page:${next.id}` : `day:${this.today}`);
    }
    const again = { ...book.pages[at]!, id: crypto.randomUUID() };
    const body = book.body(leaf);
    book.remove(leaf);
    said.tell(say("Note removed"), {
      label: say("Undo"),
      run: () => {
        if (!this.add(again, at)) return;
        book.write(`page:${again.id}`, body);
        this.select(`page:${again.id}`);
      },
    });
  }

  private add(page: PageEntry, at?: number): boolean {
    const { book, said } = this.parts;
    if (book.pages.length < MOST_PAGES) return book.add([page], at);
    said.tell(noRoom());
    return false;
  }

  /** Takes away a note that nobody wrote on. */
  sweep(leaf = this.leaf): void {
    const { book } = this.parts;
    const page = book.page(leaf);
    const { text, ink, files } = book.body(leaf);
    if (!page || !book.isLoaded(leaf) || page.name.trim() || text.trim()) return;
    if (Object.keys({ ...ink, ...files }).length) return;
    if (leaf === this.leaf) this.goTo(`day:${this.today}`);
    book.remove(leaf);
  }

  /** Follows the clock. Says which page to show, because that of today goes on to the next day. */
  private turnDay(): string {
    const onToday = this.leaf === `day:${this.today}`;
    this.today = dayOf(new Date());
    clearTimeout(this.midnight);
    this.midnight = setTimeout(
      () => this.checkDay(),
      new Date().setHours(24, 0, 0, 0) - Date.now(),
    );
    return onToday ? `day:${this.today}` : this.leaf;
  }

  checkDay(): void {
    const { today } = this;
    const { book, editor, shown } = this.parts;
    if (!shown()) return;
    const leaf = this.turnDay();
    if (this.today === today) return;
    book.open(this.today);
    const { activeElement } = document;
    this.wantsFocus =
      leaf !== this.leaf && this.fine.matches && editor.root.contains(activeElement);
    this.draw(leaf);
  }

  private goToFirst(): void {
    const [page] = this.parts.book.pages;
    this.goTo(page ? `page:${page.id}` : `day:${this.today}`);
  }

  /** Shows a page, and the list that it stands in. */
  private goTo(leaf: string): void {
    this.mode = leaf.startsWith("day:") ? "calendar" : "notes";
    this.draw(leaf);
  }

  /** Shows a page, or the same one, as it is now, and everything that says something about it. */
  private draw(leaf = this.leaf): void {
    const { leaf: left } = this;
    const { book, editor, layout, said, scroll } = this.parts;
    const turned = leaf !== left;
    if (turned) layout.backToPen();
    if (turned && layout.penPaper) this.positions.set(left, scroll.scrollTop);
    const writable = book.has(leaf);
    const page = book.page(leaf);
    const day = leaf.slice(4);
    editor.show(leaf, book.body(leaf), {
      name: page ? page.name || say("New note") : say("Days"),
      kind: page?.kind ?? "days",
      hint: this.hint(page, day),
      writable,
      day: page ? dayOf(new Date(page.createdAt || Date.now())) : day,
    });
    if (turned) {
      book.drafts.flush(left);
      if (page) this.lastNote = leaf;
      else this.lastDay = leaf;
    }
    this.drawHead();
    this.drawAround();
    if (turned) this.turn(left !== "");
    const place = this.positions.get(leaf);
    if (writable && place) {
      scroll.scrollTop = place;
      this.positions.delete(leaf);
    }
    this.updateMeta();
    this.dress();
    this.settled();
    this.parts.changed();
    said.rest();
    if (writable && this.wantsFocus) this.focus();
  }

  /** What stands on a page while it is empty. */
  private hint(page: PageEntry | undefined, day: string): string {
    if (page?.kind === "copy") return say("New prompt");
    if (page) return say("Start writing, or type / for blocks…");
    return day === this.today
      ? say("What is today for? Type / for formatting…")
      : say("What is this day for?");
  }

  /** Begins a page that was turned at its top. */
  private turn(moves: boolean): void {
    const { editor, chrome, scroll } = this.parts;
    editor.writing.resetRunway();
    this.parts.turned();
    scroll.scrollTop = 0;
    chrome.wake();
    const now = performance.now();
    const quick = now - this.turnedAt < TURNS_FOR;
    this.turnedAt = now;
    this.turning?.cancel();
    this.turning = undefined;
    const { motion, paper } = document.documentElement.dataset;
    if (!moves || quick || this.still.matches || motion === "reduce" || paper === "on") return;
    this.turning = scroll.animate(
      [
        { opacity: 0, translate: "0 4px" },
        { opacity: 1, translate: "0 0" },
      ],
      TURN,
    );
  }

  private drawHead(): void {
    const { page, day } = this;
    const { head, book } = this.parts;
    if (page) head.page(page, book.categories);
    else {
      head.date(day, day === this.today);
      this.placeWeekArrows();
    }
  }

  /** What shows of a page beside it: its line in the list, and the mark under its day. */
  private drawAround(): void {
    this.drawSidebar();
    this.drawWeek();
  }

  drawSidebar(): void {
    const { mode, today, leaf } = this;
    const { chrome, layout, sidebar } = this.parts;
    chrome.setBackTitle(mode);
    if (!layout.sidebarCollapsed) sidebar.draw({ mode, today, leaf });
  }

  private drawWeek(): void {
    const { book, week } = this.parts;
    week.root.hidden = !this.isDay;
    if (!this.isDay) return;
    week.draw(this.day, this.today, (day) => book.summary(`day:${day}`)?.title);
  }

  placeWeekArrows(): void {
    if (!this.isDay) return;
    const { head, paper, week } = this.parts;
    const compact = this.touch.matches && paper.clientWidth < 9 * 48 + 16;
    week.placeArrows(compact ? head.root : undefined);
  }

  private updateMeta(): void {
    const { page, day } = this;
    const { chrome, editor } = this.parts;
    const written = page ? page.updatedAt || page.createdAt : 0;
    const today = day === this.today ? say("Today") : day;
    chrome.updateMeta({
      isDay: !page,
      isPrompt: page?.kind === "copy",
      pinned: page?.pinned === true,
      stamp: page ? formatShortTime(written, this.today) || say("Just now") : today,
      created: formatFullDateTime(page?.createdAt ?? 0),
      updated: formatFullDateTime(written),
      ...countWords(editor.lines),
    });
  }

  dress(): void {
    const { editor, margin } = this.parts;
    margin.draw(!editor.tasks);
  }

  private settled(): void {
    const { editor, toolbox } = this.parts;
    toolbox.setPaper(editor.activePaper());
    toolbox.history(editor.canUndo, editor.canRedo);
  }

  private focus(): void {
    this.wantsFocus = false;
    const { book, editor, head } = this.parts;
    if (head.focusEmptyName()) return;
    const { text, ink } = book.body(this.leaf);
    if (!text.trim() && !Object.keys(ink).length) editor.focusStart();
  }
}
