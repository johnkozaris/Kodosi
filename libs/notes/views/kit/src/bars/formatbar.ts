import { say } from "@notes/words";
import { iconButton, make } from "../dom";
import { blockKey, type InlineFormat, type InsertAction, inlineKeys } from "../page/formats";
import type { LineKind } from "../page/lines";

interface Hooks {
  block(action: InsertAction): void;
  inline(format: InlineFormat): void;
  toggle(): void;
}

/** The keys that format what a person types. */
export class FormatBar {
  readonly root = make("div", "format-bar float");
  /** What a phone has over its keyboard: the keys for most lines, and one that shows all of them. */
  readonly row = make("div", "typing-row float");
  private readonly allKey = iconButton("row-key", "format", say("Format"));
  private readonly keys = new Map<InsertAction, HTMLButtonElement>();

  constructor(hooks: Hooks) {
    for (const bar of [this.root, this.row]) {
      bar.setAttribute("role", "toolbar");
      bar.setAttribute("aria-label", say("Formatting"));
    }
    const blocks = (...actions: InsertAction[]) =>
      actions.map((action) => {
        const key = blockKey("fmt-btn", action, hooks.block);
        this.keys.set(action, key);
        return key;
      });
    const sep = () => make("span", "sep");
    this.root.append(
      ...blocks("h1", "h2", "h3"),
      sep(),
      ...inlineKeys("fmt-btn", hooks.inline),
      sep(),
      ...blocks("ul", "ol", "open"),
      sep(),
      ...blocks("quote", "table", "code", "hr"),
      sep(),
      ...blocks("ink", "file"),
    );
    this.allKey.addEventListener("click", hooks.toggle);
    this.row.append(
      this.allKey,
      ...(["open", "ul", "table", "file"] as const).map((action) =>
        blockKey("row-key", action, hooks.block),
      ),
    );
    this.open = false;
  }

  set open(open: boolean) {
    this.root.hidden = !open;
    this.allKey.setAttribute("aria-pressed", String(open));
  }

  /** What the line at the caret is. */
  mark(kind: LineKind | undefined): void {
    if (this.root.hidden) return;
    const active = kind === "done" ? "open" : kind;
    for (const [action, key] of this.keys)
      key.setAttribute("aria-pressed", String(action === active));
  }
}
