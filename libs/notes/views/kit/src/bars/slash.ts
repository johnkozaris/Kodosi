import { say } from "@notes/words";
import { button, make } from "../dom";
import { BLOCKS, type InsertAction } from "../page/formats";
import { icon } from "../signs";

/** Between the menu and the line, and between the menu and the edge of the page. */
const OFF = 6;

/** The menu that a slash at the start of a line opens. */
export class SlashMenu {
  readonly root = make("div", "slash-menu");
  private items: InsertAction[] = [];
  private index = 0;
  private readonly onPick: (action: InsertAction) => void;

  constructor(onPick: (action: InsertAction) => void) {
    this.onPick = onPick;
    this.root.hidden = true;
    this.root.setAttribute("role", "listbox");
    this.root.setAttribute("aria-label", say("Insert"));
  }

  show(query: string, anchor: DOMRect, container: HTMLElement): void {
    const q = query.trim().toLowerCase();
    this.items = (Object.keys(BLOCKS) as InsertAction[]).filter((action) => {
      const { title, words } = BLOCKS[action];
      return title().toLowerCase().includes(q) || words.includes(q);
    });
    if (!this.items.length) {
      this.hide();
      return;
    }
    this.index = Math.min(this.index, this.items.length - 1);
    this.render();
    this.root.hidden = false;
    this.place(anchor, container.getBoundingClientRect());
    this.reveal();
  }

  /** Below the line, or above it where there is more room. */
  private place(line: DOMRect, page: DOMRect): void {
    const { style, scrollHeight, offsetWidth } = this.root;
    const [above, below] = [line.top - page.top, page.bottom - line.bottom];
    const under = below >= Math.min(above, scrollHeight + 3 * OFF);
    style.setProperty("--room", `${(under ? below : above) - 2 * OFF}px`);
    style.top = under ? `${page.height - below + OFF}px` : "auto";
    style.bottom = under ? "auto" : `${page.height - above + OFF}px`;
    style.left = `${Math.max(OFF, Math.min(page.width - offsetWidth - OFF, line.left - page.left))}px`;
  }

  private reveal(): void {
    this.root.children[this.index]?.scrollIntoView({ block: "nearest" });
  }

  hide(): void {
    this.root.hidden = true;
    this.index = 0;
  }

  handleKey(event: KeyboardEvent): boolean {
    if (this.root.hidden || !this.items.length) return false;
    const step = { ArrowDown: 1, ArrowUp: this.items.length - 1 }[event.key];
    if (step) {
      this.index = (this.index + step) % this.items.length;
      this.render();
      this.reveal();
    } else if (event.key === "Enter" || event.key === "Tab") this.pick(this.items[this.index]!);
    else if (event.key === "Escape") this.hide();
    else return false;
    event.preventDefault();
    return true;
  }

  private pick(action: InsertAction): void {
    this.hide();
    this.onPick(action);
  }

  private render(): void {
    this.root.replaceChildren(
      ...this.items.map((action, at) => {
        const row = button("slash-row");
        row.addEventListener("click", () => this.pick(action));
        row.setAttribute("role", "option");
        row.setAttribute("aria-selected", String(at === this.index));
        row.classList.toggle("active", at === this.index);
        row.append(icon(BLOCKS[action].icon), make("span", "", BLOCKS[action].title()));
        return row;
      }),
    );
  }
}
