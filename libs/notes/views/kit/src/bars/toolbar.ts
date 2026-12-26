import { say } from "@notes/words";
import {
  atCaret,
  button,
  iconButton,
  isOpen,
  label,
  make,
  menuKey,
  popover,
  toolButton,
} from "../dom";
import { blockKey, type InlineFormat, type InsertAction, inlineKeys } from "../page/formats";
import type { LineKind } from "../page/lines";
import type { RailMode } from "../sidebar/sidebar";
import { icon } from "../signs";

interface TopBarHooks {
  toggleSidebar(): void;
  newNote(): void;
  toggleFormatBar(): void;
  togglePens(): void;
  undo(): void;
  redo(): void;
  addPicture(): void;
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
  private readonly penKey = toolButton("bar-btn", "pen", say("Draw"));
  private readonly undoKey = toolButton("bar-btn step-key", "undo", say("Undo"));
  private readonly redoKey = toolButton("bar-btn step-key", "redo", say("Redo"));
  private readonly attachBtn = iconButton("bar-btn desktop-only", "attach", say("Attach file"));
  private readonly shareBtn = button("bar-btn share-btn");
  private readonly moreBtn = iconButton("bar-btn", "more", say("More"));
  private readonly mobileFmtBtn = iconButton("dock-btn", "format", say("Format"));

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
  private pensOut = false;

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
    label(this.shareBtn, say("Share"));

    this.backBtn.append(icon("before"), this.backLabel);
    this.backBtn.addEventListener("click", () => this.hooks.toggleSidebar());

    const left = make("div", "topbar-left");
    left.append(this.backBtn, this.sidebarBtn, this.quickNewBtn, this.stampBtn);

    const right = make("div", "topbar-right");
    right.append(
      this.penKey,
      this.undoKey,
      this.redoKey,
      this.formatBtn,
      this.attachBtn,
      this.shareBtn,
      this.moreBtn,
    );

    this.topBar.append(left, right);

    this.mobileDock.setAttribute("role", "toolbar");
    this.mobileDock.setAttribute("aria-label", say("Formatting"));
    atCaret(this.mobileFmtBtn, hooks.toggleFormatBar);
    const blocks = (["open", "ul", "table", "file"] as const).map((action) =>
      blockKey("dock-btn", action, onBlock),
    );
    this.mobileDock.append(this.mobileFmtBtn, ...blocks);

    this.sidebarBtn.addEventListener("click", () => this.hooks.toggleSidebar());
    this.quickNewBtn.addEventListener("click", () => this.hooks.newNote());
    this.formatBtn.addEventListener("click", () => this.hooks.toggleFormatBar());
    this.penKey.addEventListener("click", () => this.hooks.togglePens());
    this.undoKey.addEventListener("click", () => this.hooks.undo());
    this.redoKey.addEventListener("click", () => this.hooks.redo());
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

  /** Whether there is something to take back, and something to bring back. */
  steps(undo: boolean, redo: boolean): void {
    this.undoKey.disabled = !undo;
    this.redoKey.disabled = !redo;
  }

  useKeyboard(enabled: boolean): void {
    const words = enabled ? say("Keyboard") : say("Format");
    if (this.formatBtn.getAttribute("aria-label") === words) return;
    for (const key of [this.formatBtn, this.mobileFmtBtn]) {
      key.replaceChildren(icon(enabled ? "keyboard" : "format"));
      label(key, words);
    }
  }

  setFormatOpen(open: boolean): void {
    this.formatOpen = open;
    this.formatBar.hidden = !open;
    this.formatBtn.setAttribute("aria-pressed", String(open));
    this.mobileFmtBtn.setAttribute("aria-pressed", String(open));
    if (open) this.wake();
  }

  setPensOut(out: boolean): void {
    this.pensOut = out;
    this.penKey.setAttribute("aria-pressed", String(out));
    if (out) this.wake();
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
    if (isOpen(this.infoPopover)) this.drawInfo();
    if (isOpen(this.morePopover)) this.drawMore();
  }

  noteTyping(): void {
    if (this.formatOpen || this.pensOut) return;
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
    this.morePopover.replaceChildren(
      menuKey("canvas", say("Add from the canvas"), hooks.addPicture),
    );
    if (!meta.isDay)
      this.morePopover.append(
        make("hr", "rule"),
        menuKey("pin", meta.pinned ? say("Unpin note") : say("Pin note"), hooks.togglePin),
        menuKey(
          "prompts",
          meta.isPrompt ? say("Switch to normal note") : say("Use as prompts page"),
          hooks.togglePromptMode,
        ),
        make("hr", "rule"),
        menuKey("trash", say("Remove note"), hooks.deleteNote, "danger"),
      );
    for (const key of this.morePopover.querySelectorAll("button"))
      key.setAttribute("role", "menuitem");
  }
}
