import { say } from "@notes/words";
import type { Book } from "./book";
import { Calendar } from "./calendar";
import { categoryForm } from "./category";
import { formatDayHeading } from "./dates";
import {
  button,
  composingKey,
  dropZone,
  icon,
  iconButton,
  isOpen,
  label,
  make,
  popover,
} from "./dom";
import { CHOICES, type Choices, chosen, NoteList, USUAL } from "./notelist";

export type RailMode = "notes" | "calendar";

const SEARCHES_FROM = 2;
const SEARCHES_AFTER = 120;

interface Hooks {
  close(): void;
  modeChanged(mode: RailMode): void;
  picked(leaf: string): void;
  created(): void;
  removed(leaf: string): void;
  importMarkdown(): void;
  droppedMarkdown(files: readonly File[]): void;
  contextMenu(leaf: string, x: number, y: number, source?: HTMLElement): void;
  queryChanged(query: string): void;
}

/** What the person has before them. */
export interface Place {
  readonly mode: RailMode;
  readonly today: string;
  readonly leaf: string;
}

export class Sidebar {
  readonly root = make("aside", "sidebar");
  readonly filterPopover = popover(
    "notes-filter",
    say("Filter notes"),
    () => this.drawFilters(),
    "filter-popover",
  );
  readonly categoryPopover = popover(
    "notes-categories",
    say("Categories"),
    () => this.drawCategories(),
    "cat-menu-popover",
  );

  private readonly tabs = {
    notes: button("rail-tab"),
    calendar: button("rail-tab"),
  };
  private readonly panes = {
    notes: make("div", "rail-pane"),
    calendar: make("div", "rail-pane"),
  };
  private readonly track = make("div", "seg-track");
  private readonly searchKey = iconButton("rail-btn", "search", say("Search notes"));
  private readonly categoryKey = button("cat-compact");
  private readonly searchRow = make("div", "rail-search-row");
  private readonly search = make("input", "search-input");
  private readonly clearKey = iconButton("search-clear", "close", say("Clear search"));
  private readonly chips = make("div", "active-chips");
  private readonly count = make("span", "rail-count");
  private readonly filterKey = iconButton("rail-foot-btn", "filter", say("Filter notes"));
  private readonly notes: NoteList;
  private readonly calendar: Calendar;

  private place: Place = { mode: "notes", today: "", leaf: "" };
  private query = "";
  private category: string | undefined;
  private choices = USUAL;
  private searching = false;
  private found: ReadonlySet<string> = new Set();
  private searchTimer: ReturnType<typeof setTimeout> | undefined;
  private readonly book: Book;
  private readonly hooks: Hooks;

  constructor(book: Book, hooks: Hooks) {
    this.book = book;
    this.hooks = hooks;
    this.notes = new NoteList(book, { ...hooks, cleared: () => this.clear() });
    this.calendar = new Calendar(book, hooks);
    this.root.setAttribute("aria-label", say("Notes"));
    this.panes.notes.append(...this.buildNotes());
    const foot = make("div", "rail-foot");
    foot.append(this.calendar.count, this.importKey());
    this.panes.calendar.append(...this.calendar.parts, foot);
    this.root.append(this.buildHead(), this.panes.notes, this.panes.calendar);
    dropZone(
      this.root,
      (over) => this.root.classList.toggle("drop-target", over),
      (files) => {
        const notes = files.filter(
          ({ name, type }) => /\.(md|markdown|txt)$/i.test(name) || type.startsWith("text/"),
        );
        if (notes.length) hooks.droppedMarkdown(notes);
        return notes.length > 0;
      },
    );
  }

  private buildHead(): HTMLElement {
    const { track, tabs, hooks } = this;
    track.setAttribute("role", "tablist");
    track.setAttribute("aria-label", say("Notes"));
    for (const mode of ["notes", "calendar"] as const) {
      const [tab, pane] = [tabs[mode], this.panes[mode]];
      tab.id = `tab-${mode}`;
      pane.id = `panel-${mode}`;
      tab.setAttribute("role", "tab");
      tab.setAttribute("aria-controls", pane.id);
      pane.setAttribute("role", "tabpanel");
      pane.setAttribute("aria-labelledby", tab.id);
      tab.addEventListener("click", () => hooks.modeChanged(mode));
      track.append(tab);
    }
    tabs.notes.append(make("span", "", say("Notes")));
    track.addEventListener("keydown", (event) => {
      if (event.metaKey || event.ctrlKey || event.altKey || composingKey(event)) return;
      const other = event.target === tabs.notes ? tabs.calendar : tabs.notes;
      const target = {
        Home: tabs.notes,
        End: tabs.calendar,
        ArrowLeft: other,
        ArrowRight: other,
      }[event.key];
      if (!target) return;
      event.preventDefault();
      target.focus();
    });

    this.searchKey.addEventListener("click", () => {
      const calendar = this.place.mode === "calendar";
      if (calendar) hooks.modeChanged("notes");
      this.searching = calendar || !this.searching || this.query !== "";
      this.showSearch();
      if (this.searching) requestAnimationFrame(() => this.search.focus());
    });
    const close = iconButton("rail-btn rail-close", "close", say("Close"));
    close.addEventListener("click", hooks.close);
    const head = make("div", "rail-head");
    head.append(track, this.searchKey, close);
    return head;
  }

  private buildNotes(): HTMLElement[] {
    const actions = make("div", "rail-action-row");
    const newKey = button("new-wide desktop-only");
    const words = make("span", "new-wide-lhs");
    words.append(icon("plus"), make("span", "", say("New note")));
    const mac = /Mac|iPhone|iPad/.test(navigator.platform);
    newKey.append(words, make("kbd", "", mac ? "⌘N" : "Ctrl+N"));
    label(newKey, say("New note"));
    newKey.addEventListener("click", this.hooks.created);
    this.categoryKey.setAttribute("popovertarget", this.categoryPopover.id);
    actions.append(newKey, this.categoryKey);

    const well = make("div", "search-well");
    const glass = icon("search");
    glass.classList.add("search-icon");
    this.search.type = "search";
    this.search.placeholder = say("Search notes…");
    this.search.setAttribute("aria-label", say("Search notes"));
    this.clearKey.hidden = true;
    well.append(glass, this.search, this.clearKey);
    this.searchRow.append(well);
    this.searchRow.hidden = true;
    this.search.addEventListener("input", (event) => {
      if (!(event instanceof InputEvent && event.isComposing)) this.look(this.search.value);
    });
    this.search.addEventListener("compositionend", () => this.look(this.search.value));
    this.search.addEventListener("keydown", (event) => this.onSearchKey(event));
    this.clearKey.addEventListener("click", () => {
      this.look("");
      this.search.focus();
    });

    this.filterKey.setAttribute("popovertarget", this.filterPopover.id);
    const left = make("div", "rail-foot-left");
    left.append(this.count, this.filterKey);
    const smallNewKey = button("mobile-new-btn mobile-only");
    smallNewKey.append(icon("plus"), make("span", "", say("New note")));
    smallNewKey.addEventListener("click", this.hooks.created);
    const right = make("div", "rail-foot-right");
    right.append(this.importKey(), smallNewKey);
    const foot = make("div", "rail-foot");
    foot.append(left, right);
    return [actions, this.searchRow, this.chips, this.notes.root, foot];
  }

  private onSearchKey(event: KeyboardEvent): void {
    if (composingKey(event)) return;
    const first = this.notes.root.querySelector<HTMLElement>(".note-row-main");
    if (event.key === "ArrowDown" && first) first.focus();
    else if (event.key !== "Escape") return;
    else if (this.query) this.look("");
    else {
      this.searching = false;
      this.showSearch();
    }
    event.preventDefault();
    if (event.key === "Escape") event.stopPropagation();
  }

  /** Import makes a new note, so it stands at the foot of the list in both tabs, and nowhere else. */
  private importKey(): HTMLButtonElement {
    const key = button("rail-import-btn");
    key.append(icon("file"), make("span", "", say("Import .md")));
    label(key, say("Import Markdown (.md)"));
    key.addEventListener("click", this.hooks.importMarkdown);
    return key;
  }

  /** The category that new notes get. */
  get activeCategory(): string {
    return this.category ?? "";
  }

  focusSearch(): void {
    this.searching = true;
    this.showSearch();
    requestAnimationFrame(() => {
      this.search.focus();
      this.search.select();
    });
  }

  private showSearch(): void {
    const shows = this.place.mode === "notes" && (this.searching || this.query !== "");
    this.searchRow.hidden = !shows;
    this.searchKey.setAttribute("aria-pressed", String(shows));
  }

  /** Looks for words, here at once and then in the whole notebook. */
  private look(words: string): void {
    if (this.search.value !== words) this.search.value = words;
    if (this.query === words) return;
    clearTimeout(this.searchTimer);
    this.query = words;
    this.found = new Set();
    this.clearKey.hidden = words === "";
    const query = words.trim();
    this.hooks.queryChanged(query);
    this.draw();
    if (query.length >= SEARCHES_FROM)
      this.searchTimer = setTimeout(() => this.book.search(query), SEARCHES_AFTER);
  }

  searchResult(query: string, leaves: readonly string[]): void {
    if (query !== this.query.trim()) return;
    this.found = new Set(leaves);
    this.draw();
  }

  private choose(some: Partial<Choices>): void {
    this.choices = { ...this.choices, ...some };
    this.draw();
  }

  private clear(): void {
    this.choose(USUAL);
    this.look("");
  }

  draw(place = this.place): void {
    const { track, tabs, panes } = this;
    if (place.today !== this.place.today) this.drawTab(place.today);
    this.place = place;
    track.dataset.mode = place.mode;
    for (const mode of ["notes", "calendar"] as const) {
      const shows = mode === place.mode;
      tabs[mode].tabIndex = shows ? 0 : -1;
      tabs[mode].setAttribute("aria-selected", String(shows));
      panes[mode].hidden = !shows;
    }
    this.showSearch();
    if (place.mode === "calendar") this.calendar.draw(place);
    else this.drawNotes();
  }

  private drawTab(today: string): void {
    const { monthShort, number } = formatDayHeading(today);
    const leaf = make("span", "cal-tiny");
    leaf.append(make("span", "cal-tiny-month", monthShort), make("span", "cal-tiny-day", number));
    this.tabs.calendar.replaceChildren(leaf, make("span", "", say("Calendar")));
  }

  private drawNotes(): void {
    const { book, choices, place, found } = this;
    if (this.category && !book.categories.includes(this.category)) this.category = undefined;
    const { category } = this;
    const name = category === undefined ? say("All") : category || say("Uncategorized");
    this.categoryKey.classList.toggle("scoped", category !== undefined);
    this.categoryKey.replaceChildren(make("span", "cat-compact-label", name), icon("chevronDown"));

    const others = chosen(choices);
    this.filterKey.classList.toggle("active", others.length > 0);
    this.chips.hidden = !others.length;
    this.chips.replaceChildren(
      ...others.map((choice) => {
        const chip = button("filter-chip");
        const names: Record<string, () => string> = CHOICES[choice].names;
        chip.append(make("span", "", names[choices[choice]]!()), icon("close"));
        chip.addEventListener("click", () => this.choose({ [choice]: USUAL[choice] }));
        return chip;
      }),
    );
    const query = this.query.trim();
    const count = this.notes.draw({ ...place, choices, category, query, found });
    this.count.textContent = count === 1 ? say("1 note") : say("{count} notes", { count });
    if (isOpen(this.filterPopover)) this.drawFilters();
    if (isOpen(this.categoryPopover)) this.drawCategories();
  }

  private drawCategories(): void {
    const { book } = this;
    const list = make("div", "cat-pop-list");
    const row = (text: string, category: string | undefined) => {
      const picked = this.category === category;
      const count = book.pages.filter(
        (page) => category === undefined || page.category === category,
      ).length;
      if (category === "" && !count) return;
      const key = button("cat-menu-main");
      key.classList.toggle("is-chosen", picked);
      key.setAttribute("aria-current", String(picked));
      key.append(
        icon(picked ? "check" : "tag"),
        make("span", "cat-menu-name", text),
        make("span", "cat-menu-count", String(count)),
      );
      key.addEventListener("click", () => {
        this.category = category;
        this.categoryPopover.hidePopover();
        this.draw();
      });
      const line = make("div", "cat-menu-row");
      line.append(key);
      if (category) {
        const remove = iconButton("cat-menu-del", "trash", say("Remove category"));
        remove.addEventListener("click", () => book.removeCategory(category));
        line.append(remove);
      }
      list.append(line);
    };
    row(say("All notes"), undefined);
    for (const category of book.categories) row(category, category);
    if (book.categories.length) row(say("Uncategorized"), "");
    const form = categoryForm((name) => {
      this.category = name;
      this.categoryPopover.hidePopover();
      book.addCategory(name);
    });
    this.categoryPopover.replaceChildren(
      make("div", "pop-heading", say("Categories")),
      list,
      make("hr", "rule"),
      form,
    );
  }

  private drawFilters(): void {
    const parts: HTMLElement[] = (["date", "content", "sort"] as const).map((choice) => {
      const grid = make("div", "pill-grid");
      for (const [value, name] of Object.entries(CHOICES[choice].names)) {
        const pill = button("pill", name());
        pill.setAttribute("aria-pressed", String(this.choices[choice] === value));
        pill.addEventListener("click", () => this.choose({ [choice]: value }));
        grid.append(pill);
      }
      const box = make("div", "pop-section");
      box.append(make("div", "pop-heading", CHOICES[choice].heading()), grid);
      return box;
    });
    if (chosen(this.choices).length) {
      const reset = button("pop-reset", say("Reset filters"));
      reset.addEventListener("click", () => this.choose(USUAL));
      parts.push(reset);
    }
    this.filterPopover.replaceChildren(...parts);
  }
}
