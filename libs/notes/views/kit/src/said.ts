import type { Reach } from "@notes/contract";
import { language, say } from "@notes/words";
import type { Book } from "./book";
import { dateOf, later } from "./dates";
import { button, make } from "./dom";

const SAID_FOR = 2200;
const ACTS_FOR = 7000;

interface Hooks {
  /** The page that shows. */
  leaf(): string;
  /** The notebook did not open yet, and it is late. */
  late(): boolean;
  copy(): void;
  discarded(): void;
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

/** The line under the page: what just happened, or else what keeps the notes from being saved and synced. */
export class Said {
  readonly root = make("p", "said");
  private silence: ReturnType<typeof setTimeout> | undefined;
  private readonly book: Book;
  private readonly hooks: Hooks;

  constructor(book: Book, hooks: Hooks) {
    this.book = book;
    this.hooks = hooks;
    this.root.setAttribute("role", "status");
  }

  tell(words: string, action?: { label: string; run(): void }): void {
    clearTimeout(this.silence);
    delete this.root.dataset.quiet;
    this.root.replaceChildren(words);
    if (action) {
      const key = button("act", action.label);
      key.addEventListener("click", () => {
        this.quiet();
        action.run();
      });
      this.root.append(key);
    }
    this.silence = setTimeout(() => this.quiet(), action ? ACTS_FOR : SAID_FOR);
    this.hooks.changed();
  }

  quiet(): void {
    clearTimeout(this.silence);
    this.silence = undefined;
    this.rest();
    this.hooks.changed();
  }

  rest(): void {
    if (this.silence !== undefined) return;
    const trouble = this.book.drafts.trouble(this.hooks.leaf());
    if (trouble) {
      delete this.root.dataset.quiet;
      const ink = Object.keys(this.book.body(this.hooks.leaf()).ink).length > 0;
      const recover = button("act", ink ? say("Retry save") : say("Copy"));
      recover.addEventListener("click", () => {
        if (ink) this.book.drafts.retry(this.hooks.leaf());
        else this.hooks.copy();
      });
      const discardKey = button("act", say("Discard edits"));
      discardKey.addEventListener("click", () => {
        this.book.drafts.drop(this.hooks.leaf());
        this.hooks.discarded();
      });
      const why =
        trouble === "full" ? say("This page is full.") : say("This note could not be saved.");
      this.root.replaceChildren(why, recover, discardKey);
      this.hooks.changed();
      return;
    }
    const asks = this.hooks.late()
      ? say("Your notes open when Kodosi has connected.")
      : this.book.full
        ? say("Saved on this device. Sync storage is full.")
        : this.oversizedNote();
    const words = asks || held(this.book.held);
    this.root.toggleAttribute("data-quiet", asks === "");
    if (this.root.textContent !== words) this.root.replaceChildren(words);
  }

  private oversizedNote(): string {
    const unit = this.book.oversized;
    if (!unit) return "";
    let name = say("All notes");
    if (unit.startsWith("week:")) {
      const monday = unit.slice(5);
      name = new Intl.DateTimeFormat(language(), { dateStyle: "medium" }).formatRange(
        dateOf(monday),
        dateOf(later(monday, 6)),
      );
    } else if (unit.startsWith("page:")) {
      name = this.book.pages.find((page) => page.id === unit.slice(5))?.name || say("Note");
    } else if (unit.startsWith("file:")) {
      name = say("Attachment");
    }
    return say("Saved only on this device: {name}. Make it smaller to sync.", { name });
  }
}
