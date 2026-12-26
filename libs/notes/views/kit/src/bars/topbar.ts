import { say } from "@notes/words";
import { isOpen, label, make, menuKey, popover, toolButton } from "../dom";
import { type GlyphName, glyph } from "../signs";

interface Hooks {
  toggleList(): void;
  newNote(): void;
  togglePens(): void;
  undo(): void;
  redo(): void;
  toggleFormat(): void;
  toggleFocus(): void;
  addPicture(): void;
  attachFile(): void;
  share(): void;
  chooseCategory(): void;
  togglePin(): void;
  togglePrompts(): void;
  remove(): void;
}

/** How the notebook lies in its window, as far as the keys show it. */
interface Look {
  /** The list lies over the page, and the head of the page stands up here. */
  readonly overlay: boolean;
  readonly listOpen: boolean;
  readonly pensOut: boolean;
  readonly formatOpen: boolean;
  /** Whether the pen writes, until the person asks for the keyboard. */
  readonly penFirst: boolean;
  /** Only the page shows. */
  readonly focused: boolean;
}

/** What the menu says of the page. */
interface Facts {
  readonly isDay: boolean;
  readonly isPrompt: boolean;
  readonly pinned: boolean;
  readonly created: string;
  readonly updated: string;
  readonly words: number;
  readonly chars: number;
}

const WRITES_FOR = 4500;

function dress(key: HTMLButtonElement, sign: GlyphName, words: string): void {
  if (key.getAttribute("aria-label") === words) return;
  key.replaceChildren(glyph(sign));
  label(key, words);
}

/** What floats at the head of the page: the way to the list, the pens, a menu, and the key that leaves only the page. */
export class TopBar {
  readonly root = make("header", "topbar");
  readonly menu = popover("notes-more", say("More"), () => this.drawMenu(), "more-popover");

  private readonly listKey = toolButton("tool", "sidebar", say("Toggle sidebar"));
  private readonly newKey = toolButton("tool new-key", "plus", say("New note"));
  private readonly penKey = toolButton("tool", "pen", say("Draw"));
  private readonly undoKey = toolButton("tool step-key", "undo", say("Undo"));
  private readonly redoKey = toolButton("tool step-key", "redo", say("Redo"));
  private readonly formatKey = toolButton("tool format-key", "format", say("Format"));
  private readonly menuKey = toolButton("tool more-key", "more", say("More"));
  private readonly focusKey = toolButton("tool", "tuck", say("Only the page"));
  private readonly start = make("div", "float topbar-start");
  private readonly tools = make("div", "float");
  private readonly hooks: Hooks;
  private overlay = false;
  /** Whether the bar steps back while the person types. */
  private recedes = true;
  private writes: ReturnType<typeof setTimeout> | undefined;
  private facts: Facts = {
    isDay: false,
    isPrompt: false,
    pinned: false,
    created: "",
    updated: "",
    words: 0,
    chars: 0,
  };

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.menu.setAttribute("role", "menu");
    this.menuKey.popoverTargetElement = this.menu;
    for (const [key, run] of [
      [this.listKey, hooks.toggleList],
      [this.newKey, hooks.newNote],
      [this.penKey, hooks.togglePens],
      [this.undoKey, hooks.undo],
      [this.redoKey, hooks.redo],
      [this.formatKey, hooks.toggleFormat],
      [this.focusKey, hooks.toggleFocus],
    ] as const)
      key.addEventListener("click", run);
    this.start.append(this.listKey, this.newKey);
    this.tools.append(
      this.penKey,
      this.undoKey,
      this.redoKey,
      make("span", "sep"),
      this.formatKey,
      this.menuKey,
    );
    const focus = make("div", "float");
    focus.append(this.focusKey);
    this.root.append(this.start, this.tools, focus);
    for (const sign of ["pointerenter", "focusin"])
      this.root.addEventListener(sign, () => this.wake());
  }

  /** Takes the head of the page between its keys. */
  take(head: HTMLElement): void {
    if (head.nextElementSibling !== this.newKey) this.newKey.before(head);
  }

  show({ overlay, listOpen, pensOut, formatOpen, penFirst, focused }: Look): void {
    this.overlay = overlay;
    this.start.hidden = this.tools.hidden = focused;
    if (overlay) dress(this.listKey, "list", say("Notes"));
    else dress(this.listKey, "sidebar", say("Toggle sidebar"));
    this.listKey.setAttribute("aria-expanded", String(listOpen));
    this.newKey.hidden = listOpen;
    this.penKey.setAttribute("aria-pressed", String(pensOut));
    if (penFirst) dress(this.formatKey, "keyboard", say("Keyboard"));
    else dress(this.formatKey, "format", say("Format"));
    this.formatKey.setAttribute("aria-pressed", String(formatOpen));
    if (focused) dress(this.focusKey, "expand", say("Show the tools"));
    else dress(this.focusKey, "tuck", say("Only the page"));
    this.recedes = !overlay && !pensOut && !formatOpen;
    if (!this.recedes) this.wake();
  }

  /** Whether there is something to take back, and something to bring back. */
  steps(undo: boolean, redo: boolean): void {
    this.undoKey.disabled = !undo;
    this.redoKey.disabled = !redo;
  }

  tell(facts: Facts): void {
    this.facts = facts;
    if (isOpen(this.menu)) this.drawMenu();
  }

  /** The person types, so the words are what counts. */
  recede(): void {
    if (!this.recedes) return;
    clearTimeout(this.writes);
    this.root.dataset.writing = "true";
    this.writes = setTimeout(() => this.wake(), WRITES_FOR);
  }

  wake(): void {
    clearTimeout(this.writes);
    delete this.root.dataset.writing;
  }

  private drawMenu(): void {
    const { facts, hooks, overlay } = this;
    const { isDay, isPrompt, pinned, created, updated, words, chars } = facts;
    const rule = () => make("hr", "rule");
    const keys: HTMLElement[] = [
      menuKey("canvas", say("Add from the canvas"), hooks.addPicture),
      menuKey("attach", say("Attach file"), hooks.attachFile),
      rule(),
      menuKey("share", say("Share"), hooks.share),
    ];
    if (!isDay) {
      if (overlay) keys.push(menuKey("tag", say("Category"), hooks.chooseCategory));
      keys.push(
        menuKey("pin", pinned ? say("Unpin note") : say("Pin note"), hooks.togglePin),
        menuKey(
          "prompts",
          isPrompt ? say("Switch to normal note") : say("Use as prompts page"),
          hooks.togglePrompts,
        ),
        rule(),
        menuKey("trash", say("Remove note"), hooks.remove, "danger"),
      );
    }
    for (const key of keys)
      if (key instanceof HTMLButtonElement) key.setAttribute("role", "menuitem");
    const about = make("div", "facts");
    for (const [name, value] of [
      [say("Words"), words],
      [say("Characters"), chars],
      [say("Updated"), updated],
      [say("Created"), created],
    ] as const) {
      const row = make("div", "fact", name);
      row.append(make("span", "", String(value)));
      if (value !== "") about.append(row);
    }
    this.menu.replaceChildren(...keys, rule(), about);
  }
}
