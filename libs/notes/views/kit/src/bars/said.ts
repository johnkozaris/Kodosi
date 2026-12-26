import type { Reach } from "@notes/contract";
import { say } from "@notes/words";
import type { Book } from "../book/book";
import { formatDays, later } from "../dates";
import { button, make } from "../dom";

const SAID_FOR = 2200;
const ACTS_FOR = 7000;
const LATE_AFTER = 2500;

interface Act {
  readonly label: string;
  run(): void;
}

interface Hooks {
  /** The page that shows. */
  leaf(): string;
  /** Who answered on a page that nobody has looked at yet, and the key that shows it. */
  news(): { readonly words: string; readonly show: Act } | undefined;
  copy(): void;
  changed(): void;
}

function held(reach: Reach | undefined): string {
  switch (reach) {
    case "offline":
      return say("Saved on this device. Your notes sync when Kodosi has connected.");
    case "signIn":
      return say("Saved on this device. Sign in to sync your notes.");
    case "approval":
      return say("Saved on this device. Your notes sync when you approve this device.");
    case "update":
      return say("Saved on this device. Update Kodosi to sync your notes.");
    default:
      return "";
  }
}

/** The line under the page: what just happened, or else what waits there and what keeps the notes from being saved. */
export class Said {
  readonly root = make("p", "said");
  private silence: ReturnType<typeof setTimeout> | undefined;
  private lateness: ReturnType<typeof setTimeout> | undefined;
  private late = false;
  private readonly book: Book;
  private readonly hooks: Hooks;

  constructor(book: Book, hooks: Hooks) {
    this.book = book;
    this.hooks = hooks;
    this.root.setAttribute("role", "status");
  }

  /** The notes show from now on. When they do not open soon, the line says why. */
  open(): void {
    clearTimeout(this.lateness);
    this.late = false;
    this.lateness = setTimeout(() => {
      this.late = true;
      this.rest();
    }, LATE_AFTER);
  }

  private put(words: string, acts: readonly Act[]): void {
    delete this.root.dataset.quiet;
    const keys = acts.map(({ label, run }) => {
      const key = button("act", label);
      key.addEventListener("click", run);
      return key;
    });
    this.root.replaceChildren(words, ...keys);
    this.hooks.changed();
  }

  tell(words: string, ...acts: readonly Act[]): void {
    clearTimeout(this.silence);
    const run = (act: Act) => () => {
      this.quiet();
      act.run();
    };
    this.put(
      words,
      acts.map((act) => ({ label: act.label, run: run(act) })),
    );
    this.silence = setTimeout(() => this.quiet(), acts.length ? ACTS_FOR : SAID_FOR);
  }

  quiet(): void {
    clearTimeout(this.silence);
    this.silence = undefined;
    this.rest();
    this.hooks.changed();
  }

  /** What stands there while nothing happens. */
  rest(): void {
    if (this.silence !== undefined) return;
    const leaf = this.hooks.leaf();
    const { drafts } = this.book;
    const trouble = drafts.trouble(leaf);
    if (trouble) {
      const drawn = Object.keys(this.book.body(leaf).ink).length > 0;
      this.put(
        trouble === "full" ? say("This page is full.") : say("This note could not be saved."),
        [
          drawn
            ? { label: say("Retry save"), run: () => drafts.retry(leaf) }
            : { label: say("Copy"), run: this.hooks.copy },
          { label: say("Discard edits"), run: () => drafts.discard(leaf) },
        ],
      );
      return;
    }
    const news = this.hooks.news();
    if (news) {
      this.put(news.words, [news.show]);
      return;
    }
    const asks =
      this.late && !this.book.ready
        ? say("Your notes open when Kodosi has connected.")
        : this.book.full
          ? say("Saved on this device. Sync storage is full.")
          : this.oversized();
    const words = asks || held(this.book.held);
    this.root.toggleAttribute("data-quiet", asks === "");
    if (this.root.textContent !== words) this.root.replaceChildren(words);
  }

  private oversized(): string {
    const unit = this.book.oversized;
    if (!unit) return "";
    let name = say("All notes");
    if (unit.startsWith("week:")) {
      const monday = unit.slice(5);
      name = formatDays(monday, later(monday, 6));
    } else if (unit.startsWith("page:")) name = this.book.page(unit)?.name || say("Note");
    else if (unit.startsWith("file:")) name = say("Attachment");
    return say("Saved only on this device: {name}. Make it smaller to sync.", { name });
  }
}
