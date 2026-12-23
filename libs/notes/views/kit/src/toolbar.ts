import { say } from "@notes/words";
import {
  atCaret,
  button,
  type IconName,
  icon,
  iconButton,
  isOpen,
  label,
  make,
  menuKey,
  popover,
} from "./dom";
import type { LineKind } from "./lines";
import type { RailMode } from "./sidebar";

export type InlineFormat = "bold" | "italic" | "strike" | "code";
export type InsertAction =
  | "h1"
  | "h2"
  | "h3"
  | "ul"
  | "ol"
  | "open"
  | "quote"
  | "code"
  | "table"
  | "hr"
  | "ink"
  | "file"
  | "timestamp";

/** What can come to the lines at the caret, in the order of the menu that a slash opens. */
export const BLOCKS: Readonly<
  Record<InsertAction, { icon: IconName; title(): string; words: string }>
> = {
  h1: { icon: "format", title: () => say("Heading 1"), words: "h1 heading title" },
  h2: { icon: "format", title: () => say("Heading 2"), words: "h2 heading subtitle" },
  h3: { icon: "format", title: () => say("Heading 3"), words: "h3 heading section" },
  ul: { icon: "bullet", title: () => say("Bullet list"), words: "bullet list ul" },
  ol: { icon: "numbered", title: () => say("Numbered list"), words: "numbered list ol" },
  open: { icon: "checklist", title: () => say("Checklist"), words: "todo task check" },
  table: { icon: "table", title: () => say("Table"), words: "table grid columns" },
  quote: { icon: "quote", title: () => say("Quote"), words: "quote callout" },
  code: { icon: "codeBlock", title: () => say("Code block"), words: "code snippet block" },
  hr: { icon: "divider", title: () => say("Divider"), words: "divider rule line hr" },
  ink: { icon: "pen", title: () => say("Sketch"), words: "draw sketch pen ink" },
  file: { icon: "attach", title: () => say("Attach file"), words: "file image attach" },
  timestamp: { icon: "clock", title: () => say("Date & time"), words: "date time now stamp" },
};

const FORMATS: readonly [InlineFormat, string, () => string][] = [
  ["bold", "B", () => say("Bold")],
  ["italic", "I", () => say("Italic")],
  ["strike", "S", () => say("Strikethrough")],
  ["code", "", () => say("Inline code")],
];

function letterKey(className: string, letters: string, title: string): HTMLButtonElement {
  const key = button(className, letters);
  label(key, title);
  return key;
}

function blockKey(
  className: string,
  action: InsertAction,
  run: (action: InsertAction) => void,
): HTMLButtonElement {
  const { icon, title } = BLOCKS[action];
  const key = /^h\d$/.test(action)
    ? letterKey(className, action.toUpperCase(), title())
    : iconButton(className, icon, title());
  return atCaret(key, () => run(action));
}

function inlineKeys(className: string, run: (format: InlineFormat) => void): HTMLButtonElement[] {
  return FORMATS.map(([format, letter, title]) => {
    const key = letter
      ? letterKey(`${className} fmt-${format}`, letter, title())
      : iconButton(className, "code", title());
    return atCaret(key, () => run(format));
  });
}

interface TopBarHooks {
  toggleSidebar(): void;
  newNote(): void;
  toggleFormatBar(): void;
  toggleDrawMode(): void;
  toolsAtBottom(): boolean | undefined;
  moveTools(): void;
  attachFile(): void;
  togglePin(): void;
  togglePromptMode(): void;
  deleteNote(): void;
}

export interface NoteMetaInfo {
  readonly isDay: boolean;
  readonly isPrompt: boolean;
  readonly pinned: boolean;
  readonly stamp: string;
  readonly created: string;
  readonly updated: string;
  readonly words: number;
  readonly chars: number;
}

export class EditorChrome {
  readonly topBar = make("header", "topbar");
  readonly formatBar = make("div", "format-bar");
  readonly mobileDock = make("div", "mobile-dock");
  readonly morePopover = popover("notes-more", say("More"), () => this.drawMore(), "more-popover");
  readonly infoPopover = popover(
    "notes-info",
    say("Note info"),
    () => this.drawInfo(),
    "info-popover",
  );

  private readonly sidebarBtn = iconButton(
    "bar-btn desktop-only",
    "sidebar",
    say("Toggle sidebar"),
  );
  private readonly backBtn = button("bar-btn back-btn mobile-only");
  private readonly backLabel = make("span", "", say("Notes"));
  private readonly quickNewBtn = iconButton("bar-btn desktop-only", "plus", say("New note"));
  private readonly stampBtn = button("stamp-btn");
  private readonly formatBtn = iconButton("bar-btn desktop-only", "format", say("Format"));
  private readonly penBtn = iconButton("bar-btn desktop-only", "pen", say("Draw"));
  private readonly attachBtn = iconButton("bar-btn desktop-only", "attach", say("Attach file"));
  private readonly shareBtn = button("bar-btn share-btn");
  private readonly moreBtn = iconButton("bar-btn", "more", say("More"));
  private readonly mobileFmtBtn = iconButton("dock-btn", "format", say("Format"));
  private readonly mobilePenBtn = iconButton("dock-btn", "pen", say("Draw"));

  private readonly formatKeys = new Map<InsertAction, HTMLButtonElement>();
  private readonly hooks: TopBarHooks;
  private meta: NoteMetaInfo = {
    isDay: false,
    isPrompt: false,
    pinned: false,
    stamp: "",
    created: "",
    updated: "",
    words: 0,
    chars: 0,
  };
  private writingTimer: ReturnType<typeof setTimeout> | undefined;
  private formatOpen = false;
  private drawingOn = false;

  constructor(
    hooks: TopBarHooks,
    onBlock: (action: InsertAction) => void,
    onInline: (fmt: InlineFormat) => void,
  ) {
    this.hooks = hooks;

    this.stampBtn.setAttribute("popovertarget", this.infoPopover.id);
    this.morePopover.setAttribute("role", "menu");
    this.moreBtn.setAttribute("popovertarget", this.morePopover.id);
    this.shareBtn.setAttribute("popovertarget", "notes-share");
    this.shareBtn.append(icon("share"), make("span", "share-label", say("Share")));
    label(this.shareBtn, say("Share or send to agent"));

    this.backBtn.append(icon("before"), this.backLabel);
    this.backBtn.addEventListener("click", () => this.hooks.toggleSidebar());

    const left = make("div", "topbar-left");
    left.append(this.backBtn, this.sidebarBtn, this.quickNewBtn, this.stampBtn);

    const right = make("div", "topbar-right");
    right.append(this.formatBtn, this.penBtn, this.attachBtn, this.shareBtn, this.moreBtn);

    this.topBar.append(left, right);

    this.mobileDock.setAttribute("role", "toolbar");
    this.mobileDock.setAttribute("aria-label", say("Formatting"));
    atCaret(this.mobileFmtBtn, hooks.toggleFormatBar);
    atCaret(this.mobilePenBtn, hooks.toggleDrawMode);
    const blocks = (["open", "ul", "table", "file"] as const).map((action) =>
      blockKey("dock-btn", action, onBlock),
    );
    this.mobileDock.append(this.mobileFmtBtn, ...blocks, this.mobilePenBtn);

    this.sidebarBtn.addEventListener("click", () => this.hooks.toggleSidebar());
    this.quickNewBtn.addEventListener("click", () => this.hooks.newNote());
    this.formatBtn.addEventListener("click", () => this.hooks.toggleFormatBar());
    this.penBtn.addEventListener("click", () => this.hooks.toggleDrawMode());
    this.attachBtn.addEventListener("click", () => this.hooks.attachFile());

    this.topBar.addEventListener("pointerenter", () => this.wake());
    this.topBar.addEventListener("focusin", () => this.wake());

    this.buildFormatBar(onBlock, onInline);
  }

  private buildFormatBar(
    onBlock: (action: InsertAction) => void,
    onInline: (fmt: InlineFormat) => void,
  ): void {
    this.formatBar.setAttribute("role", "toolbar");
    this.formatBar.setAttribute("aria-label", say("Formatting"));
    this.formatBar.hidden = true;

    const blocks = (...actions: InsertAction[]) =>
      actions.map((action) => {
        const key = blockKey("fmt-btn", action, onBlock);
        this.formatKeys.set(action, key);
        return key;
      });
    const sep = () => make("span", "fmt-sep");
    this.formatBar.append(
      ...blocks("h1", "h2", "h3"),
      sep(),
      ...inlineKeys("fmt-btn", onInline),
      sep(),
      ...blocks("ul", "ol", "open"),
      sep(),
      ...blocks("quote", "table", "code", "hr"),
      sep(),
      ...blocks("ink", "file"),
    );
  }

  setSidebarCollapsed(collapsed: boolean): void {
    this.sidebarBtn.setAttribute("aria-expanded", String(!collapsed));
    this.quickNewBtn.hidden = !collapsed;
  }

  inlineHeading(heading: HTMLElement): void {
    this.stampBtn.before(heading);
  }

  inlineToggle(toggle: HTMLButtonElement): void {
    if (toggle.nextElementSibling !== this.formatBtn) this.formatBtn.before(toggle);
  }

  useFingerTool(): void {
    for (const key of [this.penBtn, this.mobilePenBtn]) {
      key.replaceChildren(icon("finger"));
      label(key, say("Draw with finger"));
    }
  }

  useKeyboard(enabled: boolean): void {
    for (const key of [this.formatBtn, this.mobileFmtBtn]) {
      key.replaceChildren(icon(enabled ? "keyboard" : "format"));
      label(key, enabled ? say("Keyboard") : say("Format"));
      key.setAttribute("aria-pressed", String(this.formatOpen));
    }
  }

  setFormatOpen(open: boolean): void {
    this.formatOpen = open;
    this.formatBar.hidden = !open;
    this.formatBtn.setAttribute("aria-pressed", String(open));
    this.mobileFmtBtn.setAttribute("aria-pressed", String(open));
    this.showMoreKey();
    if (open) this.wake();
  }

  setDrawMode(on: boolean): void {
    this.drawingOn = on;
    this.penBtn.setAttribute("aria-pressed", String(on));
    this.mobilePenBtn.setAttribute("aria-pressed", String(on));
    if (on) this.wake();
  }

  setBackTitle(mode: RailMode): void {
    this.backLabel.textContent = mode === "calendar" ? say("Calendar") : say("Notes");
  }

  setActiveKind(kind: LineKind | undefined): void {
    const active = kind === "done" ? "open" : kind;
    for (const [id, btn] of this.formatKeys) {
      btn.setAttribute("aria-pressed", String(id === active));
    }
  }

  updateMeta(meta: NoteMetaInfo): void {
    this.meta = meta;
    this.stampBtn.textContent = meta.stamp;
    this.stampBtn.hidden = !meta.stamp;
    this.showMoreKey();
    if (isOpen(this.infoPopover)) this.drawInfo();
    if (isOpen(this.morePopover)) this.drawMore();
  }

  noteTyping(): void {
    if (this.formatOpen || this.drawingOn) return;
    clearTimeout(this.writingTimer);
    this.topBar.dataset.writing = "true";
    this.writingTimer = setTimeout(() => this.wake(), 4500);
  }

  wake(): void {
    clearTimeout(this.writingTimer);
    delete this.topBar.dataset.writing;
  }

  private drawInfo(): void {
    const { updated, created, words, chars } = this.meta;
    const facts: [string, string][] = [
      [say("Updated"), updated],
      [say("Created"), created],
      [say("Words"), String(words)],
      [say("Characters"), String(chars)],
    ];
    const rows = facts.flatMap(([name, value]) => {
      const row = make("div", "info-row");
      row.append(make("span", "info-key", name), make("span", "info-val", value));
      return value ? row : [];
    });
    this.infoPopover.replaceChildren(...rows);
  }

  private drawMore(): void {
    const { hooks, meta } = this;
    const items: HTMLElement[] = [];
    const bottom = hooks.toolsAtBottom();
    if (bottom !== undefined) {
      items.push(
        bottom
          ? menuKey("toolsTop", say("Move tools to top"), hooks.moveTools)
          : menuKey("toolsBottom", say("Move tools to bottom"), hooks.moveTools),
      );
    }
    if (!meta.isDay) {
      items.push(
        menuKey("pin", meta.pinned ? say("Unpin note") : say("Pin note"), hooks.togglePin),
        menuKey(
          "prompts",
          meta.isPrompt ? say("Switch to normal note") : say("Use as prompts page"),
          hooks.togglePromptMode,
        ),
        make("hr", "rule"),
        menuKey("trash", say("Remove note"), hooks.deleteNote, "danger"),
      );
    }
    this.morePopover.replaceChildren(...items);
    for (const key of this.morePopover.querySelectorAll("button"))
      key.setAttribute("role", "menuitem");
  }

  /** A calendar day has nothing of its own in the menu, so its key leaves unless the tools can move. */
  private showMoreKey(): void {
    this.moreBtn.hidden = this.meta.isDay && this.hooks.toolsAtBottom() === undefined;
  }
}

export class SelectionBubble {
  readonly root = make("div", "bubble");

  constructor(onInline: (fmt: InlineFormat) => void, onCopy: () => void, onSend: () => void) {
    this.root.hidden = true;
    this.root.setAttribute("role", "toolbar");
    this.root.setAttribute("aria-label", say("Formatting"));

    this.root.append(
      ...inlineKeys("bubble-btn", onInline),
      make("span", "bubble-sep"),
      atCaret(iconButton("bubble-btn", "copy", say("Copy")), onCopy),
      atCaret(iconButton("bubble-btn", "send", say("Send to agent")), onSend),
    );
  }

  position(rect: DOMRect | undefined, container: HTMLElement): void {
    if (!rect || (rect.width === 0 && rect.height === 0)) {
      this.root.hidden = true;
      return;
    }
    const hostRect = container.getBoundingClientRect();
    this.root.hidden = false;
    const width = this.root.offsetWidth;
    const left = Math.max(
      12,
      Math.min(hostRect.width - width - 12, rect.left - hostRect.left + rect.width / 2 - width / 2),
    );
    const top = Math.max(8, rect.top - hostRect.top - this.root.offsetHeight - 6);
    this.root.style.left = `${left}px`;
    this.root.style.top = `${top}px`;
  }

  hide(): void {
    this.root.hidden = true;
  }
}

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
    const hostRect = container.getBoundingClientRect();
    const left = Math.max(12, Math.min(hostRect.width - 230, anchor.left - hostRect.left));
    const below = anchor.bottom - hostRect.top + 6;
    const menuHeight = this.root.offsetHeight || 220;
    const top =
      below + menuHeight > hostRect.height - 12
        ? Math.max(8, anchor.top - hostRect.top - menuHeight - 6)
        : below;
    this.root.style.left = `${left}px`;
    this.root.style.top = `${top}px`;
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
  }
}
