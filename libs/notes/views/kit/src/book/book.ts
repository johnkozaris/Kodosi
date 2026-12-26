import type {
  Artwork,
  Asked,
  Body,
  DayEntry,
  File,
  LeafSummary,
  PageEntry,
  Question,
  Reach,
  SyncState,
  Target,
  ToNotes,
  Tools,
  ToView,
} from "@notes/contract";
import { mondayOf } from "../dates";
import { Soon, Waits } from "../time";
import { BLANK, Drafts } from "./drafts";
import { Files } from "./files";
import { Answer } from "./frames";
import { carried, type List, sameList, touched, whole } from "./list";
import { summaryOf, unmarked } from "./summary";

const QUIET = 250;
const SAVE_WITHIN = 2000;
const PATIENCE = 4000;
const TIMES_WITHIN = 30_000;
const LIST_PATIENCE = 8000;
/** The app says when it cannot bring one. A large one takes a while on a slow line. */
const PICTURE_PATIENCE = 60_000;

type FromCanvas = Extract<ToView, { type: "gallery" | "artwork" }>;
export type Answered = Extract<ToView, { type: "answered" }>;

interface Hooks {
  /** The notebook opened, and may be another one than before. */
  opened(replaced: boolean): void;
  /** The notes, their categories or the days with something on them are others now. */
  listed(): void;
  changed(leaf: string): void;
  /** An attachment came back without what is in it. */
  lost(leaf: string): void;
  /** Whether everything is saved and synced may be another answer now. */
  standing(): void;
  fileLoaded(id: string): void;
  /** Others can be asked now, or do something else. */
  targets(targets: readonly Target[], last: string | undefined): void;
  asked(asks: readonly Asked[]): void;
  /** What an agent answered stands on its page now. */
  answered(answer: Answered): void;
  /** How the person left the tools on this device. */
  tools(tools: Tools): void;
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
  ready = false;
  full = false;
  oversized: string | undefined;
  held: Reach | undefined;
  private epoch = "";
  /** The list as this view has it, the one that the notebook said last, and one on its way there. */
  private list: List = { pages: [], categories: [] };
  private listed: Listed = { rev: 1, ...this.list };
  private posted: (List & { again: boolean }) | undefined;
  private patience: ReturnType<typeof setTimeout> | undefined;
  private readonly listing = new Soon(() => this.sendList());
  /** What the notebook said of the pages and days, for those that are not here. */
  private pageSummaries: ReadonlyMap<string, LeafSummary> = new Map();
  private daySummaries: ReadonlyMap<string, LeafSummary> = new Map();
  private readonly weeks = new Set<string>();
  private readonly deferred = new Set<string>();
  /** What the notebook did not answer yet, by name. */
  private readonly asked = new Map<string, ToNotes>();
  private readonly reads = new Waits();
  private readonly canvases = new Waits<FromCanvas>();
  private readonly questions = new Waits();
  private requests = 0;
  private readonly answer = new Answer();
  private thisWeek = "";
  /** The tools as the notebook has them. */
  private tools = "";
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

  /** Sends all that the notebook does not have. */
  flush(): void {
    this.sendList(true);
    this.drafts.flushAll();
  }

  close(): void {
    this.flush();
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

  /** What a list says of a page, if there is something on it. */
  summary(leaf: string): LeafSummary | undefined {
    if (this.drafts.has(leaf)) return summaryOf(this.drafts.body(leaf));
    return this.daySummaries.get(leaf) ?? this.pageSummaries.get(leaf);
  }

  /** The days that have something on them, the last one first. */
  get calendar(): [string, LeafSummary][] {
    const leaves = [...this.daySummaries.keys(), ...this.drafts.leaves];
    const days = new Set(leaves.filter((leaf) => leaf.startsWith("day:")));
    return [...days]
      .sort()
      .reverse()
      .flatMap((leaf) => {
        const summary = this.summary(leaf);
        return summary ? [[leaf.slice(4), summary]] : [];
      });
  }

  isLoaded(leaf: string): boolean {
    if (!this.ready) return false;
    // The notebook says which days have something on them, so the others are blank.
    const blank = leaf.startsWith("day:") && this.weeks.has(mondayOf(leaf.slice(4)));
    return this.drafts.has(leaf) || (blank && !this.deferred.has(leaf));
  }

  /** Whether a page can be written on. One that is not here is asked for, a day with its week. */
  has(leaf: string): boolean {
    const monday = leaf.startsWith("day:") ? mondayOf(leaf.slice(4)) : undefined;
    if (monday) this.week(monday);
    if (this.isLoaded(leaf)) return true;
    if (this.ready && (monday ? this.weeks.has(monday) : this.page(leaf)))
      this.ask(leaf, { type: "getLeaf", leaf });
    return false;
  }

  /** Reads a page. Says no when it does not come in time. */
  async read(leaf: string): Promise<boolean> {
    return this.has(leaf) || (await this.reads.for(leaf, PATIENCE)) === true;
  }

  get pages(): readonly PageEntry[] {
    return this.list.pages;
  }

  page(leaf: string): PageEntry | undefined {
    return this.pages.find((page) => `page:${page.id}` === leaf);
  }

  get categories(): readonly string[] {
    return this.list.categories;
  }

  private week(monday: string): void {
    if (this.ready && !this.weeks.has(monday))
      this.ask(`week:${monday}`, { type: "week", view: this.view, monday });
  }

  search(query: string): void {
    if (this.ready) this.post({ type: "search", view: this.view, query });
  }

  /** The pictures on the canvases of the person, or nothing when they do not come in time. */
  async pictures(): Promise<readonly Artwork[] | undefined> {
    const answer = await this.fromCanvas();
    return answer?.type === "gallery" ? answer.items : undefined;
  }

  /** One of them, as a note can have it. */
  async picture(id: string): Promise<File | undefined> {
    const answer = await this.fromCanvas(id);
    return answer?.type === "artwork" ? (answer.file ?? undefined) : undefined;
  }

  private fromCanvas(id?: string): Promise<FromCanvas | undefined> {
    const request = ++this.requests;
    const answer = this.canvases.for(String(request), id ? PICTURE_PATIENCE : LIST_PATIENCE);
    if (this.ready) this.post({ type: "artwork", view: this.view, request, ...(id && { id }) });
    return answer;
  }

  /** Asks an agent about a page. Says whether the question is on its way. */
  async askAgent(question: Omit<Question, "view" | "id">): Promise<boolean> {
    const id = crypto.randomUUID();
    if (!this.ready) return false;
    this.post({ type: "ask", view: this.view, id, ...question });
    return (await this.questions.for(id, PATIENCE)) === true;
  }

  keepTools(tools: Tools): void {
    const now = JSON.stringify(tools);
    if (now === this.tools) return;
    this.tools = now;
    this.post({ type: "tools", ...tools });
  }

  askAgentAgain(id: string, target: string): void {
    this.post({ type: "askAgain", id, target });
  }

  /** Nobody needs the question any more. */
  letGo(id: string): void {
    this.post({ type: "askDone", id });
  }

  /** Takes an answer off its page again, at once if the person has that page in hand. */
  takeOff({ leaf, rev }: Answered): void {
    this.drafts.release();
    this.post({ type: "takeOff", leaf, rev });
  }

  /** Takes what the person wrote on the page that shows. */
  edited(leaf: string, body: Body): void {
    const page = this.page(leaf);
    if (!page && !leaf.startsWith("day:")) return;
    this.drafts.edited(leaf, body);
    if (!page) return;
    this.list = { ...this.list, pages: this.pagesWith(leaf, touched(page)) };
    if (!this.listing.waits) this.listing.in(TIMES_WITHIN);
  }

  /** Writes on a page in another way than by hand, also on one that does not show. */
  write(leaf: string, body: Body): void {
    this.edited(leaf, body);
    this.hooks.changed(leaf);
  }

  /** Changes the list, for the notebook at once or when the person stops typing. */
  private relist(change: Partial<List>, typing = false): void {
    if (!this.ready) return;
    this.turn(whole({ ...this.list, ...change }));
    if (typing) this.listing.in(QUIET, SAVE_WITHIN);
    else this.sendList();
    this.hooks.listed();
  }

  /** Adds notes that nobody wrote on yet, so they need no reading. */
  add(pages: readonly PageEntry[], at = 0): boolean {
    if (!this.ready) return false;
    for (const { id } of pages) this.drafts.keep({ leaf: `page:${id}`, rev: 1, body: BLANK });
    this.relist({ pages: this.pages.toSpliced(at, 0, ...pages) });
    return true;
  }

  remove(...leaves: readonly string[]): void {
    this.relist({ pages: this.pages.filter(({ id }) => !leaves.includes(`page:${id}`)) });
  }

  private pagesWith(leaf: string, what: Partial<PageEntry>): PageEntry[] {
    return this.pages.map((page) => (`page:${page.id}` === leaf ? { ...page, ...what } : page));
  }

  change(leaf: string, what: Partial<PageEntry>, typing = false): void {
    this.relist({ pages: this.pagesWith(leaf, what) }, typing);
  }

  pin(leaf: string): void {
    this.change(leaf, { pinned: !this.page(leaf)?.pinned });
  }

  rename(leaf: string, name: string): void {
    const page = this.page(leaf);
    if (page && page.name !== name) this.change(leaf, { name, ...touched(page) }, true);
  }

  addCategory(name: string): void {
    this.relist({ categories: [...new Set([...this.categories, name])] });
  }

  removeCategory(name: string): void {
    this.relist({
      pages: this.pages.map((page) => (page.category === name ? { ...page, category: "" } : page)),
      categories: this.categories.filter((other) => other !== name),
    });
  }

  private turn(list: List): void {
    const kept = new Set(list.pages.map((page) => page.id));
    for (const { id } of this.pages) {
      if (kept.has(id)) continue;
      const leaf = `page:${id}`;
      this.asked.delete(leaf);
      this.reads.tell(leaf, false);
      this.drafts.forget(leaf);
    }
    this.list = list;
  }

  /** One list at a time is on its way, unless it has to go now. */
  private sendList(now = false): void {
    this.listing.cancel();
    if (sameList(this.list, this.posted ?? this.listed)) return;
    if (this.posted && !now) {
      this.posted.again = true;
      return;
    }
    this.posted = { ...this.list, again: false };
    const { view, epoch } = this;
    this.post({ type: "pages", view, epoch, base: this.listed.rev, ...this.list });
    clearTimeout(this.patience);
    this.patience = setTimeout(() => {
      this.posted = undefined;
      this.sendList();
    }, PATIENCE);
  }

  /** Takes the list of the notebook, with what was done here on top that it does not have. */
  private takeList({ rev, ...list }: Listed, answers: List | undefined): boolean {
    const now = whole(list);
    const mine = whole(carried(answers ?? this.listed, this.list, now));
    const same = sameList(mine, this.list);
    this.listed = { rev, ...now };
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
        this.takeDays(message.days);
        this.pageSummaries = new Map(
          Object.entries(message.previews).map(([leaf, summary]) => [leaf, unmarked(summary)]),
        );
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
        if (message.tools) {
          this.tools = JSON.stringify(message.tools);
          this.hooks.tools(message.tools);
        }
        this.hooks.opened(replaced);
        break;
      }
      case "week":
        this.asked.delete(`week:${message.monday}`);
        this.weeks.add(message.monday);
        for (const leaf of message.deferred) this.deferred.add(leaf);
        for (const state of message.leaves) this.drafts.keep(state);
        this.hooks.listed();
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
        if (turned) this.hooks.listed();
        break;
      }
      case "days":
        this.takeDays(message.days);
        this.hooks.listed();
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
        this.canvases.tell(String(message.request), message);
        break;
      case "targets":
        this.hooks.targets(message.targets, message.last);
        break;
      case "asks":
        for (const { id } of message.asks) this.questions.tell(id, true);
        this.hooks.asked(message.asks);
        break;
      case "answered":
        this.hooks.answered(message);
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

  private takeDays(days: readonly DayEntry[]): void {
    this.daySummaries = new Map(days.map(({ day, ...said }) => [`day:${day}`, unmarked(said)]));
  }

  private sync({ oversized, unsent, reach }: SyncState): void {
    this.oversized = oversized;
    this.held = unsent ? reach : undefined;
  }
}
