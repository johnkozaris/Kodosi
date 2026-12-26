import type { LeafSummary, PageEntry } from "@notes/contract";
import { say } from "@notes/words";
import type { Book } from "../book/book";
import {
  bucketLabel,
  type DateRange,
  dateBucket,
  formatShortTime,
  matchesDateRange,
} from "../dates";
import { arrange, button, iconButton, label, make, moveFocus } from "../dom";
import { appendHighlighted } from "../page/inline";
import { icon } from "../signs";
import { dayRow } from "./calendar";

type Content = "all" | "notes" | "prompts" | "tasks" | "ink" | "files";

/** What the person chose to see, and in what order. */
export interface Choices {
  readonly date: DateRange;
  readonly content: Content;
  readonly sort: "updated" | "created" | "title";
}

export const USUAL: Choices = { date: "all", content: "all", sort: "updated" };

export const CHOICES = {
  date: {
    heading: () => say("Date"),
    names: {
      all: () => say("Any date"),
      today: () => say("Today"),
      week: () => say("Last 7 days"),
      month: () => say("Last 30 days"),
      older: () => say("Older"),
    },
  },
  content: {
    heading: () => say("Show"),
    names: {
      all: () => say("All"),
      notes: () => say("Notes"),
      prompts: () => say("Prompts"),
      tasks: () => say("Tasks"),
      ink: () => say("Sketches"),
      files: () => say("Files"),
    },
  },
  sort: {
    heading: () => say("Sort by"),
    names: {
      updated: () => say("Last edited"),
      created: () => say("Date created"),
      title: () => say("Title"),
    },
  },
} satisfies {
  [Name in keyof Choices]: { heading(): string; names: Record<Choices[Name], () => string> };
};

/** What is not as usual. */
export function chosen(choices: Choices): (keyof Choices)[] {
  return (["date", "content", "sort"] as const).filter((name) => choices[name] !== USUAL[name]);
}

interface View {
  readonly today: string;
  readonly leaf: string;
  readonly choices: Choices;
  /** All notes, those of one category, or with an empty name those that have none. */
  readonly category: string | undefined;
  readonly query: string;
  /** What the notebook found, also on pages that are not here. */
  readonly found: ReadonlySet<string>;
}

interface Note {
  readonly leaf: string;
  readonly page: PageEntry;
  readonly said: LeafSummary | undefined;
  readonly title: string;
  readonly preview: string;
  /** When it was written on last, or made, whichever the list is sorted by. */
  readonly at: number;
}

interface Row {
  readonly root: HTMLElement;
  readonly main: HTMLButtonElement;
  readonly pin: HTMLButtonElement;
  readonly more: HTMLButtonElement;
  /** What it was drawn from. */
  drawn: readonly unknown[];
}

interface Hooks {
  picked(leaf: string): void;
  created(): void;
  removed(leaf: string): void;
  contextMenu(leaf: string, x: number, y: number, source?: HTMLElement): void;
  /** Shows all notes again. */
  cleared(): void;
}

const SHOWS: Readonly<Record<Content, (note: Note) => boolean>> = {
  all: () => true,
  notes: ({ page }) => page.kind !== "copy",
  prompts: ({ page }) => page.kind === "copy",
  tasks: ({ said }) => !!said?.openTasks,
  ink: ({ said }) => !!said?.hasInk,
  files: ({ said }) => !!said?.hasFiles,
};

/** The notes in the sidebar, by the choices of the person, and the days that they look for. */
export class NoteList {
  readonly root = make("div", "note-list");
  private readonly rows = new Map<string, Row>();
  private readonly book: Book;
  private readonly hooks: Hooks;

  constructor(book: Book, hooks: Hooks) {
    this.book = book;
    this.hooks = hooks;
    this.root.setAttribute("role", "group");
    this.root.setAttribute("aria-label", say("Notes"));
    this.root.addEventListener("keydown", (event) => {
      const row = event.target instanceof HTMLElement ? event.target.closest(".note-row") : null;
      moveFocus(event, this.root, ".note-row-main", row?.querySelector(".note-row-main") ?? null);
    });
  }

  /** Draws the list, and says how many notes are in it. */
  draw(view: View): number {
    const notes = this.notes(view);
    const days = this.days(view);
    const parts: HTMLElement[] = [];
    let last = "";
    for (const note of notes) {
      const { pinned } = note.page;
      const by = view.choices.sort === "title" ? "" : dateBucket(note.at, view.today);
      const group = pinned ? "pinned" : by;
      if (group && group !== last) parts.push(make("div", "group-label", bucketLabel(group)));
      last = group;
      parts.push(this.row(note, view));
    }
    if (days.length) parts.push(make("div", "group-label", say("Calendar")), ...days);
    if (!parts.length) parts.push(this.empty(view));
    const focused = document.activeElement;
    arrange(this.root, parts);
    if (focused instanceof HTMLButtonElement && this.root.contains(focused))
      focused.focus({ preventScroll: true });
    return notes.length;
  }

  private notes({ choices, category, query, found, today }: View): Note[] {
    const needle = query.toLowerCase();
    const leaves = new Set<string>();
    const notes = this.book.pages.map((page): Note => {
      const leaf = `page:${page.id}`;
      leaves.add(leaf);
      const said = this.book.summary(leaf);
      const [title = "", preview = ""] = [page.name.trim(), said?.title, said?.preview].filter(
        (words, at, all) => words && all.indexOf(words) === at,
      );
      const { createdAt, updatedAt } = page;
      const at = choices.sort === "created" ? createdAt || updatedAt : updatedAt || createdAt;
      return { leaf, page, said, title: title || say("New note"), preview, at };
    });
    for (const leaf of this.rows.keys()) if (!leaves.has(leaf)) this.rows.delete(leaf);
    const says = ({ leaf, page, title, said }: Note) =>
      [title, said?.title, said?.preview, page.category, this.book.body(leaf).text]
        .join(" ")
        .toLowerCase()
        .includes(needle);
    return notes
      .filter(
        (note) =>
          (category === undefined || note.page.category === category) &&
          matchesDateRange(note.page.updatedAt || note.page.createdAt, choices.date, today) &&
          SHOWS[choices.content](note) &&
          (!needle || found.has(note.leaf) || says(note)),
      )
      .sort(
        (a, b) =>
          Number(b.page.pinned) - Number(a.page.pinned) ||
          (choices.sort === "title" ? a.title.localeCompare(b.title) : b.at - a.at),
      );
  }

  private days({ query, found, today, leaf }: View): HTMLElement[] {
    if (!query) return [];
    const needle = query.toLowerCase();
    const known = new Map(this.book.calendar);
    const days = [...known]
      .filter(
        ([day, { title, preview }]) =>
          found.has(`day:${day}`) || `${day} ${title} ${preview}`.toLowerCase().includes(needle),
      )
      .map(([day]) => day);
    // The notebook tells at the start only of as many days as fit in its first answer.
    const others = [...found]
      .filter((other) => other.startsWith("day:") && !known.has(other.slice(4)))
      .map((other) => other.slice(4));
    return [...days, ...others].map((day) =>
      dayRow(day, known.get(day), { today, leaf }, this.hooks),
    );
  }

  private empty({ choices, category, query }: View): HTMLElement {
    const filtered = query !== "" || chosen(choices).length > 0;
    const none = make("div", "list-empty");
    const some = filtered || category !== undefined;
    const title = some ? say("No matching notes") : say("No notes yet");
    const key = button("list-empty-btn", filtered ? say("Clear filters") : say("New note"));
    key.addEventListener("click", filtered ? this.hooks.cleared : this.hooks.created);
    none.append(make("p", "list-empty-title", title), key);
    return none;
  }

  private newRow(leaf: string): Row {
    const root = make("div", "note-row");
    const main = button("note-row-main");
    main.addEventListener("click", () => this.hooks.picked(leaf));
    root.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      this.hooks.contextMenu(leaf, event.clientX, event.clientY);
    });
    const actions = make("div", "note-row-actions");
    const pin = iconButton("sign row-act", "pin", say("Pin"));
    pin.addEventListener("click", () => this.book.pin(leaf));
    const remove = iconButton("sign row-act danger", "trash", say("Remove note"));
    remove.addEventListener("click", () => this.hooks.removed(leaf));
    actions.append(pin, remove);
    const more = iconButton("sign row-more", "more", say("More"));
    more.setAttribute("aria-haspopup", "menu");
    more.addEventListener("click", () => {
      const { right, bottom } = more.getBoundingClientRect();
      this.hooks.contextMenu(leaf, right, bottom, more);
    });
    root.append(main, actions, more);
    const row = { root, main, pin, more, drawn: [] };
    this.rows.set(leaf, row);
    return row;
  }

  private row(note: Note, { leaf, today, category, query }: View): HTMLElement {
    const { page, said, title, preview, at } = note;
    const row = this.rows.get(note.leaf) ?? this.newRow(note.leaf);
    row.root.classList.toggle("selected", note.leaf === leaf);
    if (note.leaf === leaf) row.main.setAttribute("aria-current", "page");
    else row.main.removeAttribute("aria-current");
    const from = [page, said, at, query, today, category];
    if (from.every((value, index) => value === row.drawn[index])) return row.root;
    row.drawn = from;
    row.pin.classList.toggle("active", page.pinned);
    label(row.pin, page.pinned ? say("Unpin") : say("Pin"));
    label(row.more, `${say("More")} · ${title}`);

    const top = make("div", "note-row-top");
    const name = make("span", "note-row-title clip");
    appendHighlighted(name, title, query);
    top.append(name);
    const signs = make("span", "note-row-signs");
    if (page.pinned) signs.append(icon("pinned"));
    if (page.kind === "copy") signs.append(icon("prompts"));
    if (said?.openTasks) signs.append(make("span", "row-task-count", String(said.openTasks)));
    if (said?.hasInk) signs.append(icon("pen"));
    if (said?.hasFiles) signs.append(icon("file"));
    if (signs.childElementCount) top.append(signs);

    const sub = make("div", "note-row-sub");
    const time = formatShortTime(at, today);
    if (time) sub.append(make("span", "note-row-time", time));
    if (page.category && !category) sub.append(make("span", "note-row-cat clip", page.category));
    const snippet = make("span", "note-row-snippet clip");
    const nothing = said?.hasInk ? say("Drawing") : say("No additional text");
    appendHighlighted(snippet, preview || nothing, query);
    sub.append(snippet);
    row.main.replaceChildren(top, sub);
    return row.root;
  }
}
