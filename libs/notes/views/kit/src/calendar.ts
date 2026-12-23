import type { LeafSummary } from "@notes/contract";
import { say } from "@notes/words";
import type { Book } from "./book";
import { dateOf, dayOf, formatDayHeading, monthGrid, monthLabel, weekdayLetters } from "./dates";
import { button, iconButton, make } from "./dom";

const RECENT_DAYS = 12;

interface Hooks {
  picked(leaf: string): void;
  contextMenu(leaf: string, x: number, y: number): void;
}

/** A day as a leaf of a calendar, also a tiny or a large one. */
export function leafOf(day: string, size = ""): HTMLElement {
  const { monthShort, number } = formatDayHeading(day);
  const leaf = make("span", `cal-leaf ${size}`.trim());
  leaf.append(make("span", "cal-leaf-month", monthShort), make("span", "cal-leaf-day", number));
  return leaf;
}

/** One day in a list of days. The notebook may know of it only that it has the words that are looked for. */
export function dayRow(
  day: string,
  said: LeafSummary | undefined,
  place: { today: string; leaf: string },
  hooks: Hooks,
): HTMLElement {
  const leaf = `day:${day}`;
  const { weekdayShort, number, month } = formatDayHeading(day);
  const row = make("div", "note-row cal-entry-row");
  row.classList.toggle("selected", leaf === place.leaf);
  row.addEventListener("contextmenu", (event) => {
    event.preventDefault();
    hooks.contextMenu(leaf, event.clientX, event.clientY);
  });
  const main = button("note-row-main cal-entry-main");
  main.addEventListener("click", () => hooks.picked(leaf));
  const top = make("div", "note-row-top");
  top.append(
    make(
      "span",
      "cal-entry-date",
      day === place.today ? say("Today") : `${weekdayShort} ${number}`,
    ),
    make("span", "note-row-title clip", said?.title || (said?.hasInk ? say("Drawing") : month)),
  );
  if (said?.openTasks) top.append(make("span", "row-task-count", String(said.openTasks)));
  main.append(top);
  if (said) {
    const sub = make("div", "note-row-sub");
    sub.append(make("span", "note-row-snippet clip", said.preview || month));
    main.append(sub);
  }
  row.append(main);
  return row;
}

/** The days in the sidebar: today, one month, and what was written on its days. */
export class Calendar {
  private readonly today = button("cal-today-banner");
  private readonly card = make("div", "cal-card");
  private readonly list = make("div", "note-list");
  readonly count = make("span", "rail-count clip");
  readonly parts: readonly HTMLElement[];
  /** A day in the month that shows. */
  private month = dayOf(new Date());
  private place = { today: this.month, leaf: "" };
  private readonly book: Book;
  private readonly hooks: Hooks;

  constructor(book: Book, hooks: Hooks) {
    this.book = book;
    this.hooks = hooks;
    const top = make("div", "cal-pane-top");
    top.append(this.today, this.card);
    this.parts = [top, this.list];
    this.today.addEventListener("click", () => {
      this.month = this.place.today;
      hooks.picked(`day:${this.place.today}`);
    });
    this.today.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      hooks.contextMenu(`day:${this.place.today}`, event.clientX, event.clientY);
    });
  }

  /** Another day brings its month with it. */
  draw(place: { today: string; leaf: string }): void {
    if (place.leaf !== this.place.leaf && place.leaf.startsWith("day:"))
      this.month = place.leaf.slice(4);
    this.place = place;
    const written = this.book.calendar;
    this.drawToday();
    this.drawMonth(new Set(written.map(([day]) => day)));
    const inMonth = written.filter(([day]) => day.startsWith(this.month.slice(0, 7)));
    const rows = (inMonth.length ? inMonth : written.slice(0, RECENT_DAYS)).map(([day, said]) =>
      dayRow(day, said, place, this.hooks),
    );
    const none = make("div", "list-empty");
    none.append(make("p", "list-empty-title", say("Pick any day on the calendar to write.")));
    const heading = inMonth.length ? say("Daily entries") : say("Recent daily entries");
    this.list.replaceChildren(
      ...(rows.length ? [make("div", "group-label", heading), ...rows] : [none]),
    );
    this.count.textContent =
      written.length === 1
        ? say("1 day written")
        : say("{count} days written", { count: written.length });
  }

  private drawToday(): void {
    const { today, leaf } = this.place;
    const { weekday, month } = formatDayHeading(today);
    const said = this.book.summary(`day:${today}`);
    this.today.classList.toggle("selected", !leaf.startsWith("day:") || leaf === `day:${today}`);
    const meta = make("div", "cal-today-meta");
    meta.append(
      make("span", "cal-today-title clip", `${say("Today")} · ${weekday}`),
      make("span", "cal-today-sub clip", said?.title || month),
    );
    const right = make("div", "today-right");
    if (said?.openTasks) right.append(make("span", "task-pill", String(said.openTasks)));
    this.today.replaceChildren(leafOf(today), meta, right);
  }

  private drawMonth(written: ReadonlySet<string>): void {
    const { today, leaf } = this.place;
    const picked = leaf.startsWith("day:") ? leaf.slice(4) : today;
    const month = dateOf(this.month);
    const head = make("div", "cal-nav");
    const step = (className: "before" | "after", name: string, by: number) => {
      const key = iconButton("sign cal-nav-btn", className, name);
      key.addEventListener("click", () => {
        this.month = dayOf(new Date(month.getFullYear(), month.getMonth() + by, 1, 12));
        this.draw(this.place);
      });
      return key;
    };
    head.append(
      step("before", say("Previous month"), -1),
      make("span", "cal-month-title", monthLabel(month)),
      step("after", say("Next month"), 1),
    );
    const weekdays = make("div", "cal-weekdays");
    weekdays.append(...weekdayLetters().map((letter) => make("span", "cal-wd", letter)));
    const grid = make("div", "cal-grid");
    for (const { day, num, inMonth } of monthGrid(month)) {
      const cell = button("cal-cell", String(num));
      cell.classList.toggle("outside", !inMonth);
      cell.classList.toggle("is-today", day === today);
      cell.classList.toggle("is-selected", day === picked);
      cell.setAttribute("aria-pressed", String(day === picked));
      if (written.has(day)) cell.append(make("span", "cal-cell-dot"));
      cell.addEventListener("click", () => this.hooks.picked(`day:${day}`));
      grid.append(cell);
    }
    this.card.replaceChildren(head, weekdays, grid);
  }
}
