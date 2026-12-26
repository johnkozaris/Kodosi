import { say } from "@notes/words";
import { atCaret, button, make } from "../dom";
import { BLOCKS, type InsertAction } from "../page/formats";
import { icon } from "../signs";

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
    const { style } = this.root;
    const host = container.getBoundingClientRect();
    const left = Math.max(12, Math.min(host.width - 230, anchor.left - host.left));
    // It stands on the side of the line with more room, no higher than that. Two rows always show.
    const above = anchor.top - host.top - 14;
    const below = host.bottom - anchor.bottom - 18;
    style.maxBlockSize = "";
    const whole = this.root.offsetHeight;
    const height = Math.min(whole, Math.max(above, below, 96));
    const top =
      whole > below && above > below
        ? above + 8 - height
        : host.height - 12 - Math.max(below, height);
    style.maxBlockSize = `${height}px`;
    style.left = `${left}px`;
    style.top = `${Math.max(8, top)}px`;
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
        const row = atCaret(button("slash-row"), () => this.pick(action));
        row.setAttribute("role", "option");
        row.setAttribute("aria-selected", String(at === this.index));
        row.classList.toggle("active", at === this.index);
        row.append(icon(BLOCKS[action].icon), make("span", "", BLOCKS[action].title()));
        return row;
      }),
    );
    this.root.children[this.index]?.scrollIntoView({ block: "nearest" });
  }
}
