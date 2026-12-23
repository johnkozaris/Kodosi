import { MOST_NAME_CHARS, type PageEntry } from "@notes/contract";
import { say } from "@notes/words";
import { categoryForm } from "./category";
import { formatDayHeading } from "./dates";
import { button, composingKey, icon, isOpen, label, make, menuKey, popover } from "./dom";

interface Hooks {
  renamed(name: string): void;
  named(): void;
  setCategory(category: string): void;
}

export class Head {
  readonly root = make("div", "head");
  readonly categoryPopover = popover(
    "note-category",
    say("Category"),
    () => this.drawCategories(),
    "cat-popover",
  );
  private readonly hooks: Hooks;
  private readonly name = make("div", "name");
  private readonly catBtn = button("head-cat");
  private shows = "";
  private currentCategory = "";
  private categories: readonly string[] = [];

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.editable = true;
    this.name.setAttribute("role", "textbox");
    this.name.setAttribute("aria-label", say("Title"));
    this.name.dataset.hint = say("Title");
    this.name.addEventListener("beforeinput", (event) => {
      if (event.isComposing) return;
      if (event.inputType !== "insertParagraph" && event.inputType !== "insertLineBreak") return;
      event.preventDefault();
      this.hooks.named();
    });
    this.name.addEventListener("keydown", (event) => {
      if (composingKey(event)) return;
      if (event.key === "ArrowDown") {
        event.preventDefault();
        this.hooks.named();
      }
    });
    this.name.addEventListener("input", (event) => {
      if (!event.isComposing) this.rename();
    });
    this.name.addEventListener("compositionend", () => this.rename());

    this.catBtn.setAttribute("popovertarget", this.categoryPopover.id);
  }

  set editable(enabled: boolean) {
    if (!enabled) this.name.blur();
    this.name.contentEditable = enabled ? "plaintext-only" : "false";
  }

  private rename(): void {
    const raw = this.name.textContent ?? "";
    const clean = (text: string) => text.replaceAll("\n", " ").replace(/\p{Cc}/gu, "");
    let name = clean(raw);
    const letters = [...name];
    const excess = Math.max(0, letters.length - MOST_NAME_CHARS);
    if (excess || name !== raw) {
      const selection = document.getSelection();
      const node = selection?.focusNode;
      let end = letters.length;
      if (selection && node && this.name.contains(node)) {
        const before = document.createRange();
        before.selectNodeContents(this.name);
        before.setEnd(node, selection.focusOffset);
        end = [...clean(before.toString())].length;
      }
      const at = Math.max(0, end - excess);
      letters.splice(at, excess);
      name = letters.join("");
      this.name.textContent = name;
      if (document.activeElement === this.name && this.name.firstChild) {
        selection?.collapse(this.name.firstChild, letters.slice(0, at).join("").length);
      }
    }
    this.hooks.renamed(name);
  }

  date(day: string, isToday: boolean): void {
    const key = `day:${day}:${isToday}`;
    if (this.shows === key) return;
    this.shows = key;
    this.root.classList.add("is-day");
    const { number, monthShort, weekday, month } = formatDayHeading(day);

    const leaf = make("div", "cal-leaf lg");
    leaf.append(make("span", "cal-leaf-month", monthShort), make("span", "cal-leaf-day", number));

    const words = make("span", "words");
    const primary = make("b", "", isToday ? `${say("Today")} · ${weekday}` : weekday);
    const secondary = make("i", "", month);
    words.append(primary, secondary);
    this.root.replaceChildren(leaf, words);
  }

  page({ id, name, category }: PageEntry, categories: readonly string[]): void {
    this.currentCategory = category;
    this.categories = categories;
    this.root.classList.remove("is-day");
    const key = `page:${id}`;
    if (this.shows !== key) {
      this.shows = key;
      this.name.textContent = name;
      const stack = make("div", "head-page");
      stack.append(this.name, this.catBtn);
      this.root.replaceChildren(stack);
    } else if (document.activeElement !== this.name && this.name.textContent !== name) {
      this.name.textContent = name;
    }
    this.updateCategoryButton();
    if (isOpen(this.categoryPopover)) this.drawCategories();
  }

  private updateCategoryButton(): void {
    this.catBtn.classList.toggle("assigned", this.currentCategory !== "");
    const name = this.currentCategory || say("Add category");
    label(this.catBtn, name);
    this.catBtn.replaceChildren(
      icon(this.currentCategory || this.root.closest(".topbar") ? "tag" : "plus"),
      make("span", "", name),
    );
  }

  private drawCategories(): void {
    const { currentCategory: current, categories, hooks } = this;
    const list = make("div", "cat-pop-list");
    for (const category of current ? ["", ...categories] : categories) {
      const chosen = category === current;
      const key = menuKey(
        chosen ? "check" : "tag",
        category || say("No category"),
        () => hooks.setCategory(category),
        chosen ? "is-chosen" : "",
      );
      key.setAttribute("aria-current", String(chosen));
      list.append(key);
    }
    const form = categoryForm((name) => {
      this.categoryPopover.hidePopover();
      hooks.setCategory(name);
    });
    this.categoryPopover.replaceChildren(
      make("div", "pop-heading", say("Category")),
      list,
      make("hr", "rule"),
      form,
    );
  }

  focusEmptyName(): boolean {
    if (!this.name.isConnected || this.name.textContent) return false;
    this.name.focus();
    return true;
  }

  focusName(): void {
    if (this.name.isConnected) this.name.focus();
  }
}
