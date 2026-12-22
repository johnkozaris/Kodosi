import type {
  Body,
  DayEntry,
  LeafSummary,
  PageEntry,
  Reach,
  SyncState,
  ToNotes,
  ToView,
} from "@notes/contract";
import { mondayOf } from "./dates";
import { BLANK, Drafts } from "./drafts";
import { Files } from "./files";
import { Answer } from "./frames";
import { carried, type List, sameList } from "./list";
import { Soon, Waits } from "./time";

const QUIET = 250;
const SAVE_WITHIN = 2000;
const PATIENCE = 4000;
const TIMES_WITHIN = 30_000;

interface Hooks {
  listed(replaced: boolean): void;
  changed(leaf: string): void;
  arrived(monday: string): void;
  /** An attachment came back without what is in it. */
  lost(leaf: string): void;
  /** Whether everything is saved and synced may be another answer now. */
  standing(): void;
  fileLoaded(id: string): void;
  artwork(message: Extract<ToView, { type: "gallery" | "artwork" }>): void;
  searched(query: string, leaves: readonly string[]): void;
}

interface Listed extends List {
  readonly rev: number;
}

/** The notebook as this view has it. */
export class Book {
  readonly view = crypto.randomUUID();
  readonly files: Files;
  readonly drafts: Drafts;
  pages: PageEntry[] = [];
  categories: string[] = [];
  days: readonly DayEntry[] = [];
  ready = false;
  full = false;
  oversized: string | undefined;
  held: Reach | undefined;
  private epoch = "";
  /** The list that the notebook said last, and the one of this view that is on its way to it. */
  private listed: Listed = { rev: 1, pages: [], categories: [] };
  private posted: (List & { again: boolean }) | undefined;
  private patience: ReturnType<typeof setTimeout> | undefined;
  private readonly listing = new Soon(() => this.sendList());
  private previews: Readonly<Record<string, LeafSummary>> = {};
  private readonly weeks = new Set<string>();
  private readonly deferred = new Set<string>();
  /** What the notebook did not answer yet, by name. */
  private readonly asked = new Map<string, ToNotes>();
  private readonly reads = new Waits();
  private readonly answer = new Answer();
  private thisWeek = "";
  private transfers = 0;
  private onSettled: (() => void) | undefined;
  private readonly post: (message: ToNotes) => void;
  private readonly hooks: Hooks;

  constructor(post: (message: ToNotes) => void, hooks: Hooks) {
    this.post = post;
    this.hooks = hooks;
    this.files = new Files((id) => {
      if (this.ready) this.ask(`file:${id}`, { type: "getFile", view: this.view, id });
    });
    this.drafts = new Drafts(this.view, post, this.files, {
      changed: hooks.changed,
      lost: hooks.lost,
      trouble: hooks.standing,
    });
  }

  /** Also when the connection came back. After the answer, everything goes again that had none. */
  open(today: string): void {
    this.thisWeek = mondayOf(today);
    this.post({ type: "open", view: this.view, today });
  }

  close(): void {
    this.sendList(true);
    this.drafts.flushAll();
    this.post({ type: "close", view: this.view });
  }

  private ask(name: string, message: ToNotes): void {
    if (this.asked.has(name)) return;
    this.asked.set(name, message);
    this.post(message);
  }

  /** Something that reads a file and then writes on a page. The view waits for it before it goes. */
  async transfer(work: Promise<void>): Promise<void> {
    this.transfers++;
    try {
      await work;
    } finally {
      this.transfers--;
      this.checkSaves();
    }
  }

  afterSaves(done: () => void): void {
    this.onSettled = done;
    this.checkSaves();
  }

  private checkSaves(): void {
    const done = this.onSettled;
    if (!done || this.transfers || !this.drafts.settled) return;
    this.onSettled = undefined;
    done();
  }

  body(leaf: string): Body {
    return this.drafts.body(leaf);
  }

  preview(leaf: string): LeafSummary | undefined {
    if (this.drafts.has(leaf)) return undefined;
    return leaf.startsWith("day:")
      ? this.days.find((entry) => entry.day === leaf.slice(4))
      : this.previews[leaf];
  }

  isLoaded(leaf: string): boolean {
    if (!this.ready) return false;
    // The notebook says which days have something on them, so the others are blank.
    const blank = leaf.startsWith("day:") && this.weeks.has(mondayOf(leaf.slice(4)));
    return this.drafts.has(leaf) || (blank && !this.deferred.has(leaf));
  }

  /** Whether a page can be written on. One that is not here is asked for. */
  has(leaf: string): boolean {
    if (this.isLoaded(leaf)) return true;
    const monday = leaf.startsWith("day:") ? mondayOf(leaf.slice(4)) : undefined;
    if (monday && !this.weeks.has(monday)) this.week(monday);
    else if (this.ready && (monday || this.page(leaf))) this.ask(leaf, { type: "getLeaf", leaf });
    return false;
  }

  /** Reads a page. Says no when it does not come in time. */
  async read(leaf: string): Promise<boolean> {
    return this.has(leaf) || (await this.reads.for(leaf, PATIENCE)) === true;
  }

  page(leaf: string): PageEntry | undefined {
    return this.pages.find((page) => `page:${page.id}` === leaf);
  }

  week(monday: string): void {
    if (this.ready && !this.weeks.has(monday))
      this.ask(`week:${monday}`, { type: "week", view: this.view, monday });
  }

  search(query: string): void {
    if (this.ready) this.post({ type: "search", view: this.view, query });
  }

  artwork(request: number, id?: string): void {
    if (this.ready) this.post({ type: "artwork", view: this.view, request, ...(id && { id }) });
  }

  edited(leaf: string, body: Body): void {
    const page = this.page(leaf);
    if (!page && !leaf.startsWith("day:")) return;
    this.drafts.edited(leaf, body);
    if (!page) return;
    const now = Date.now();
    this.pages = this.pages.map((other) =>
      other === page ? { ...page, createdAt: page.createdAt || now, updatedAt: now } : other,
    );
    if (!this.listing.waits) this.listing.in(TIMES_WITHIN);
  }

  /** Changes the list, for the notebook at once or when the person stops typing. */
  list(
    pages: PageEntry[],
    {
      categories = this.categories,
      typing = false,
    }: { categories?: string[]; typing?: boolean } = {},
  ): boolean {
    if (!this.ready) return false;
    this.turn({ pages, categories });
    if (typing) this.listing.in(QUIET, SAVE_WITHIN);
    else this.sendList();
    return true;
  }

  /** Adds pages that nobody wrote on yet, so they need no reading. */
  add(pages: PageEntry[], at = 0): boolean {
    if (!this.list(this.pages.toSpliced(at, 0, ...pages))) return false;
    for (const { id } of pages) this.drafts.keep({ leaf: `page:${id}`, rev: 1, body: BLANK });
    return true;
  }

  private turn({ pages, categories }: List): void {
    const kept = new Set(pages.map((page) => page.id));
    for (const { id } of this.pages) {
      if (kept.has(id)) continue;
      const leaf = `page:${id}`;
      this.asked.delete(leaf);
      this.reads.tell(leaf, false);
      this.drafts.forget(leaf);
    }
    this.pages = pages;
    this.categories = categories;
  }

  /** One list at a time is on its way, unless it has to go now. */
  private sendList(now = false): void {
    this.listing.cancel();
    const { pages, categories } = this;
    if (sameList(this, this.posted ?? this.listed)) return;
    if (this.posted && !now) {
      this.posted.again = true;
      return;
    }
    this.posted = { pages, categories, again: false };
    const { view, epoch } = this;
    const { rev: base } = this.listed;
    this.post({ type: "pages", view, epoch, base, pages, categories });
    clearTimeout(this.patience);
    this.patience = setTimeout(() => {
      this.posted = undefined;
      this.sendList();
    }, PATIENCE);
  }

  /** Takes the list of the notebook, with what was done here on top that it does not have. */
  private takeList(list: Listed, answers: List | undefined): boolean {
    const mine = carried(answers ?? this.listed, this, list);
    const same = sameList(mine, this);
    const { rev, pages, categories } = list;
    this.listed = { rev, pages, categories };
    this.turn(mine);
    return !same;
  }

  take(message: ToView): void {
    if (message.type === "part") {
      const whole = this.answer.add(message);
      if (whole) this.take(whole);
      return;
    }
    if ("to" in message && message.to !== this.view) return;
    this.hear(message);
    for (const leaf of this.reads.names) if (this.has(leaf)) this.reads.tell(leaf, true);
    this.checkSaves();
  }

  private hear(message: Exclude<ToView, { type: "part" }>): void {
    switch (message.type) {
      case "book": {
        const replaced = this.ready && this.epoch !== message.epoch;
        this.ready = true;
        this.epoch = message.epoch;
        this.days = message.days;
        this.previews = message.previews;
        this.weeks.clear();
        this.deferred.clear();
        if (message.week) this.weeks.add(message.week);
        this.takeList(message, undefined);
        for (const question of this.asked.values()) this.post(question);
        this.posted = undefined;
        this.sendList();
        this.drafts.start(message.epoch, message.leaves);
        this.week(this.thisWeek);
        this.full = message.full;
        this.sync(message);
        this.hooks.listed(replaced);
        break;
      }
      case "week":
        this.asked.delete(`week:${message.monday}`);
        this.weeks.add(message.monday);
        for (const leaf of message.deferred) this.deferred.add(leaf);
        for (const state of message.leaves) this.drafts.keep(state);
        this.hooks.arrived(message.monday);
        break;
      case "leaf": {
        const { leaf } = message;
        this.asked.delete(leaf);
        if ((leaf.startsWith("day:") || this.page(leaf)) && this.drafts.keep(message))
          this.hooks.changed(leaf);
        break;
      }
      case "saved":
      case "refused":
        this.drafts.take(message);
        break;
      case "pages": {
        if (message.epoch !== this.epoch) break;
        const answered = message.by === this.view ? this.posted : undefined;
        const turned = this.takeList(message, answered);
        if (answered) {
          this.posted = undefined;
          clearTimeout(this.patience);
          if (answered.again) this.sendList();
        }
        if (turned) this.hooks.listed(false);
        break;
      }
      case "days":
        this.days = message.days;
        this.hooks.listed(false);
        break;
      case "file":
        this.asked.delete(`file:${message.id}`);
        this.files.keep(message);
        if (message.data) this.hooks.fileLoaded(message.id);
        break;
      case "fileChanged":
        this.files.forget(message.id);
        this.asked.delete(`file:${message.id}`);
        this.hooks.fileLoaded(message.id);
        break;
      case "gallery":
      case "artwork":
        this.hooks.artwork(message);
        break;
      case "searchResult":
        this.hooks.searched(message.query, message.leaves);
        break;
      case "room":
        this.full = message.full;
        this.hooks.standing();
        break;
      case "sync":
        this.sync(message);
        this.hooks.standing();
        break;
    }
  }

  private sync({ oversized, unsent, reach }: SyncState): void {
    this.oversized = oversized;
    this.held = unsent ? reach : undefined;
  }
}
