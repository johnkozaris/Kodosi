import {
  MOST_PAGES,
  type PageEntry,
  type Target,
  type ToNotes,
  type ToView,
} from "@notes/contract";
import { say } from "@notes/words";
import { Answers } from "./answers";
import { Book } from "./book";
import { type ContextAction, ContextMenu } from "./contextmenu";
import { dayOf, formatFullDateTime, formatShortTime } from "./dates";
import { button, composingKey, dropZone, isOpen, leave, make } from "./dom";
import { Editor } from "./editor";
import { Gallery } from "./gallery";
import { Handover, type InkHost } from "./handover";
import { Head } from "./head";
import { Incoming, noRoom, type Source } from "./incoming";
import { blocks, countWords } from "./lines";
import { blankPage } from "./list";
import { Margin } from "./margin";
import { Outgoing, type Sink } from "./outgoing";
import { Said } from "./said";
import { type SharePayload, SharePopover } from "./share";
import { type RailMode, Sidebar } from "./sidebar";
import { listenForTaps } from "./taps";
import { Soon } from "./time";
import {
  BLOCKS,
  EditorChrome,
  type InlineFormat,
  type InsertAction,
  SelectionBubble,
  SlashMenu,
} from "./toolbar";
import { Toolbox } from "./toolbox";
import { Week } from "./week";

export interface Host extends Source, Sink {
  readonly overlay?: ((open: boolean) => void) | undefined;
  readonly ink?: InkHost | undefined;
  readonly newSession?: (() => void) | undefined;
  readonly share?: ((payload: SharePayload) => void) | undefined;
  readonly openUrl?: ((url: string) => void) | undefined;
}

const AROUND_WITHIN = 120;
const TURNS_FOR = 160;
const TURN: KeyframeAnimationOptions = {
  duration: TURNS_FOR,
  easing: "cubic-bezier(.23, 1, .32, 1)",
};

function narrowLayout(penPaper: boolean): boolean {
  const em = Number.parseFloat(getComputedStyle(document.documentElement).fontSize);
  return window.innerWidth < Math.max(680, (penPaper ? 33 : 37) * em);
}

export class Sheet {
  private readonly book: Book;
  private readonly editor: Editor;
  private readonly margin: Margin;
  private readonly sidebar: Sidebar;
  private readonly chrome: EditorChrome;
  private readonly bubble: SelectionBubble;
  private readonly slash: SlashMenu;
  private readonly sharePopover: SharePopover;
  private readonly gallery: Gallery;
  private readonly answers: Answers;
  private readonly contextMenu = new ContextMenu(() => this.overlayChanged());
  private readonly popovers: readonly HTMLElement[];
  private covered = false;
  private readonly week: Week;
  private readonly toolbox: Toolbox;
  readonly pen: Handover | undefined;

  private readonly shell = make("div", "shell");
  private readonly dismissSidebar = button("dismiss-sidebar");
  private readonly paper = make("main", "paper");
  private readonly scroll = make("div", "scroll");
  private readonly sheetInner = make("div", "sheet-inner");
  private readonly head: Head;
  private readonly said: Said;
  private readonly incoming: Incoming;
  private readonly outgoing: Outgoing;
  private readonly dropOverlay = make("div", "drop-overlay");
  private readonly fine = matchMedia("(pointer: fine)");
  private readonly touch = matchMedia("(pointer: coarse)");
  private readonly still = matchMedia("(prefers-reduced-motion: reduce)");

  private today = dayOf(new Date());
  private mode: RailMode = "notes";
  private lastNoteLeaf = "";
  private lastDayLeaf = `day:${this.today}`;
  private openedOnce = false;
  private readonly positions = new Map<string, number>();
  private turning: Animation | undefined;
  private turnedAt = -Infinity;
  private wantsFocus = false;
  private sidebarCollapsed = false;
  private userCollapsedSidebar = false;
  private narrow: boolean;
  private formatOpen = false;
  private drawMode = false;
  private toolsAtBottom = false;
  private stylusSeen = false;
  private targets: readonly Target[] = [];
  private rightClickSelection = "";
  private midnight: ReturnType<typeof setTimeout> | undefined;
  private readonly around = new Soon(() => this.drawAround());

  private readonly host: Host;

  constructor(host: Host, post: (message: ToNotes) => void) {
    this.host = host;
    this.narrow = narrowLayout(this.penPaper);
    this.sidebarCollapsed = this.overlaySidebar;

    this.book = new Book(post, {
      opened: (replaced) => this.opened(replaced),
      listed: () => this.listed(),
      changed: (leaf) => this.changed(leaf),
      lost: () => this.said.tell(say("That attachment is no longer available to restore.")),
      standing: () => this.said.rest(),
      fileLoaded: (id) => this.editor.refreshFile(id),
      targets: (targets) => {
        this.targets = targets;
        this.sharePopover.refresh();
        this.gallery.refresh();
      },
      asked: (asks) => this.answers.take(asks),
      searched: (query, leaves) => this.sidebar.searchResult(query, leaves),
    });
    this.said = new Said(this.book, {
      leaf: () => this.leaf,
      copy: () => void this.outgoing.toClipboard(this.outgoing.note().text),
      changed: () => this.pen?.update(),
    });

    this.editor = new Editor({
      changed: () => this.wrote(),
      held: (on) => {
        if (on) this.book.drafts.hold(this.leaf);
        else this.book.drafts.release();
      },
      erased: () => this.toolbox.erased(),
      saveInk: (strokes) => void this.outgoing.saveInk(strokes),
      copied: (line) => void this.outgoing.copy(this.thing(line)),
      getFile: (id) => this.book.files.get(id),
      saveFile: (id, meta) => this.outgoing.saveAttachment(id, meta),
      showFile: host.showFile ? (path) => void this.outgoing.showAttachment(path) : undefined,
      attachFiles: (files) => this.incoming.attach(files),
      linkClicked: (url) => {
        if (host.openUrl) host.openUrl(url);
        else void this.outgoing.copy(url);
      },
      surfacesChanged: () => this.overlayChanged(),
      selectionChanged: () => this.updateSelectionUI(),
      typed: () => this.chrome.noteTyping(),
      slashChanged: (query, anchor) => {
        if (query === undefined || !anchor) this.slash.hide();
        else this.slash.show(query, anchor, this.paper);
      },
    });
    this.incoming = new Incoming(this.book, this.editor, host, {
      tell: (words) => this.said.tell(words),
      category: () => this.sidebar.activeCategory,
      imported: (leaf) => {
        if (!this.shell.inert && this.book.page(leaf)) this.selectLeaf(leaf);
      },
    });
    this.outgoing = new Outgoing(this.book, this.editor, this.paper, host, (words) =>
      this.said.tell(words),
    );

    this.margin = new Margin(this.editor, {
      toggled: (line) => this.editor.toggle(line),
      copied: (text, key) => void this.outgoing.copy(text, key),
    });

    this.sidebar = new Sidebar(this.book, {
      close: () => this.setSidebarCollapsed(true),
      modeChanged: (mode) => this.switchMode(mode),
      picked: (leaf) => this.selectLeaf(leaf, this.fine.matches),
      created: () => this.createNote(),
      removed: (leaf) => void this.removePage(leaf),
      importMarkdown: () => this.incoming.pickNotes(),
      droppedMarkdown: (files) => this.incoming.addNotes(files),
      contextMenu: (leaf, x, y, source) => this.openListMenu(leaf, x, y, source),
      queryChanged: (query) => this.editor.setSearchQuery(query),
    });

    this.chrome = new EditorChrome(
      {
        toggleSidebar: () => this.setSidebarCollapsed(!this.sidebarCollapsed),
        newNote: () => this.createNote(),
        toggleFormatBar: () => this.setFormatOpen(!this.formatOpen),
        toggleDrawMode: () => this.setDrawMode(!this.drawMode),
        toolsAtBottom: () =>
          this.penPaper && !this.narrow && !this.formatOpen ? this.toolsAtBottom : undefined,
        moveTools: () => {
          this.toolsAtBottom = !this.toolsAtBottom;
          this.syncLayout();
        },
        attachFile: () => this.incoming.pickFiles(),
        togglePin: () => this.book.pin(this.leaf),
        togglePromptMode: () =>
          this.book.change(this.leaf, { kind: this.page?.kind === "copy" ? "notes" : "copy" }),
        deleteNote: () => void this.removePage(this.leaf),
      },
      (action) => this.runBlockAction(action, false),
      (fmt) => this.editor.applyInline(fmt),
    );

    this.bubble = new SelectionBubble(
      (fmt) => {
        this.editor.applyInline(fmt);
        this.bubble.hide();
      },
      () => {
        const text = this.editor.caret.selectedText();
        this.bubble.hide();
        if (text) void this.outgoing.copy(text);
      },
      () => {
        this.bubble.hide();
        this.sharePopover.root.showPopover();
      },
    );

    this.slash = new SlashMenu((action) => this.runBlockAction(action, true));

    this.sharePopover = new SharePopover({
      getPayload: (scope) => (scope === "note" ? this.outgoing.note() : this.outgoing.selected()),
      hasSelection: () => this.outgoing.selection !== "",
      targets: () => (host.openChat ? this.targets : undefined),
      newSession: host.newSession,
      hasInk: () => this.editor.writing.ink.strokes.length > 0,
      inkOnly: () => this.editor.writing.ink.strokes.length > 0 && !this.editor.markdown.trim(),
      saveInk: () => void this.outgoing.saveInk(this.editor.writing.ink.strokes),
      sendToTarget: (target, payload, immediate) =>
        void this.outgoing.send(target, payload, immediate),
      copyMarkdown: (payload) => void this.outgoing.copy(payload.text),
      copyPlain: (payload) => void this.outgoing.copy(payload.plainText),
      exportMarkdown: (payload) => this.outgoing.export(payload),
      ...(host.share && { systemShare: host.share }),
    });

    this.week = new Week({ picked: (day) => this.selectLeaf(`day:${day}`, this.fine.matches) });

    this.gallery = new Gallery({
      drawing: () => {
        const surface = this.editor.artworkTarget();
        return { surface, sketched: !!(surface && this.editor.inks[surface]?.sketch) };
      },
      pictures: () => this.book.pictures(),
      picture: (id) => this.book.picture(id),
      place: (surface, item, data) => this.incoming.fromCanvas(surface, item, data),
      remove: (surface) => this.editor.illustrate(surface, undefined),
      words: () => this.outgoing.selection || this.outgoing.note().plainText,
      ink: () => {
        const selection = this.editor.hand.selectedStrokes();
        const strokes = selection.length ? selection : this.editor.writing.ink.strokes;
        if (!strokes.length) return;
        return {
          selected: selection.length > 0,
          load: (most) => this.outgoing.image(strokes, most),
        };
      },
      targets: () => this.targets,
      newSession: host.newSession,
      ask: ({ target, text, ink }, sketch) =>
        this.book.askAgent({
          leaf: this.leaf,
          target: target.id,
          text,
          ...(ink && { ink }),
          ...(sketch && { sketch }),
          waits: true,
        }),
      draft:
        host.openChat && (({ target, ...draft }) => this.outgoing.openChat(target.session, draft)),
    });
    this.answers = new Answers({
      picture: (id) => this.book.picture(id),
      append: async (answer) => {
        const added = await this.incoming.answer(answer);
        this.pen?.refresh();
        return added;
      },
      replaces: (sketch) =>
        this.editor.writable && this.editor.inks[sketch]
          ? (drawn) => {
              this.editor.illustrate(sketch, drawn);
              this.pen?.refresh();
            }
          : undefined,
      again: (id) => this.book.askAgentAgain(id),
      done: (id) => this.book.forgetAnswer(id),
      open: host.openChat && ((session) => void this.outgoing.openChat(session)),
      tell: (words) => this.said.tell(words),
      changed: () => this.pen?.update(),
    });
    this.toolbox = new Toolbox({
      artwork: this.gallery.trigger,
      changed: () => {
        this.editor.hand.mode = this.toolbox.doing;
        this.editor.hand.shapeKind = this.toolbox.shape;
        this.editor.hand.nib = this.toolbox.pen;
        this.editor.hand.eraserRadius = this.toolbox.eraserRadius;
        this.pen?.update();
      },
      toggled: () => {
        this.syncLayout();
        this.pen?.refresh();
      },
      selection: () => this.editor.hand.selectedStrokes(),
      painted: (color) => this.editor.hand.paint(color),
      paperChanged: (paper) => this.editor.setPaper(paper),
      undo: () => {
        this.editor.undo();
        this.pen?.refresh();
      },
      redo: () => {
        this.editor.redo();
        this.pen?.refresh();
      },
    });

    this.head = new Head({
      renamed: (name) => this.book.rename(this.leaf, name),
      named: () => this.editor.focusStart(),
      setCategory: (category) => this.book.change(this.leaf, { category }),
    });

    this.popovers = [
      this.sidebar.filterPopover,
      this.sidebar.categoryPopover,
      this.sharePopover.root,
      this.gallery.root,
      this.chrome.morePopover,
      this.chrome.infoPopover,
      this.head.categoryPopover,
      this.toolbox.choices,
      this.toolbox.shapePopover,
      this.toolbox.paperPopover,
    ];
    this.build();
    this.pen = host.ink
      ? new Handover(host.ink, {
          editor: this.editor,
          scroll: this.scroll,
          said: this.said.root,
          floating: [this.toolbox.root, this.answers.root],
          covered: () => this.covered,
        })
      : undefined;
    if (this.pen || this.touch.matches) this.chrome.useFingerTool();
    if (this.pen) {
      this.stylusSeen = true;
      this.toolbox.show();
    }
    this.syncLayout();
    this.draw(`day:${this.today}`);
  }

  take(message: ToView): void {
    this.book.take(message);
  }

  afterSaves(done: () => void): void {
    this.book.afterSaves(done);
  }

  show(): void {
    this.outgoing.stay();
    const leaf = this.turnDay();
    this.book.open(this.today);
    this.pen?.resume();
    this.shell.inert = false;
    document.documentElement.dataset.shown = "";
    this.overlayChanged();
    this.wantsFocus = this.fine.matches && !this.penFirst;
    this.said.open();
    this.draw(leaf);
  }

  private get shown(): boolean {
    return document.documentElement.dataset.shown !== undefined;
  }

  reopen(): void {
    if (this.shown) this.book.open(this.today);
  }

  cancelPen(): void {
    this.editor.hand.penCancel();
  }

  hide(): void {
    this.cancelPen();
    if (this.penFirst && this.formatOpen) this.setFormatOpen(false);
    this.contextMenu.hide();
    this.openPicker?.hidePopover();
    this.editor.finish();
    leave(document.body);
    this.sweep(this.leaf);
    this.book.close();
    this.shell.inert = true;
    delete document.documentElement.dataset.shown;
    this.overlayChanged();
  }

  private get openPicker(): HTMLElement | undefined {
    return this.popovers.find(isOpen);
  }

  private overlayChanged(): void {
    const picker = this.openPicker;
    this.scroll.inert = this.penPaper && !!picker;
    const covered =
      !this.shell.inert &&
      !!(
        picker ||
        this.contextMenu.open ||
        this.paper.inert ||
        document.querySelector(".lightbox")
      );
    if (covered !== this.covered) {
      this.covered = covered;
      this.host.overlay?.(covered);
    }
    this.pen?.update();
  }

  dismiss(): void {
    const picker = this.openPicker;
    const picture = document.querySelector<HTMLElement>(".lightbox");
    if (picker) picker.hidePopover();
    else if (this.contextMenu.open) this.contextMenu.hide();
    else if (picture) picture.click();
    else if (this.paper.inert) this.setSidebarCollapsed(true);
  }

  private build(): void {
    const column = make("div", "column");
    this.week.root.setAttribute("aria-label", say("Days"));
    column.append(
      this.editor.writing.background,
      this.editor.root,
      this.editor.rest,
      this.editor.writing.layer,
      this.margin.root,
    );
    this.sheetInner.append(this.head.root, column);
    this.scroll.append(this.sheetInner);
    this.editor.scroller = this.scroll;
    this.editor.writing.watch(this.scroll);

    this.dropOverlay.hidden = true;
    this.dropOverlay.append(make("span", "drop-label", say("Drop files or images to attach")));

    this.paper.append(
      this.chrome.topBar,
      this.chrome.formatBar,
      this.toolbox.root,
      this.scroll,
      this.answers.root,
      this.week.root,
      this.chrome.mobileDock,
      this.bubble.root,
      this.slash.root,
      this.dropOverlay,
      this.said.root,
    );

    this.dismissSidebar.setAttribute("aria-label", say("Close"));
    this.dismissSidebar.addEventListener("click", () => this.setSidebarCollapsed(true));
    this.shell.append(this.sidebar.root, this.dismissSidebar, this.paper);
    this.shell.inert = true;

    for (const popover of this.popovers)
      popover.addEventListener("toggle", () => this.overlayChanged());
    document.body.append(
      this.shell,
      ...this.incoming.fields,
      ...this.popovers,
      this.contextMenu.root,
    );

    this.scroll.addEventListener("scroll", () => this.contextMenu.hide(), { passive: true });
    this.scroll.addEventListener(
      "pointerdown",
      (event) => {
        if (event.button === 2) this.rightClickSelection = this.outgoing.selection;
      },
      true,
    );
    this.scroll.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      if (this.editor.input === "handwriting" && event.pointerType === "touch") return;
      this.openPageMenu(event.clientX, event.clientY);
    });
    document.addEventListener("paste", (event) => this.onPaste(event));
    document.addEventListener("visibilitychange", () => this.checkDay());
    addEventListener("focus", () => this.checkDay());
    addEventListener("resize", () => {
      this.cancelPen();
      this.onResize();
      this.pen?.resume();
    });

    dropZone(
      this.paper,
      (over) => {
        this.dropOverlay.hidden = !over;
      },
      (files) => {
        this.incoming.attach(files);
        return files.length > 0;
      },
    );

    document.addEventListener("keydown", (event) => this.onGlobalKey(event));

    for (const sign of ["pointerover", "pointerdown"] as const) {
      document.addEventListener(
        sign,
        (event) => {
          const root = document.documentElement;
          if (event.pointerType === "pen") {
            root.dataset.pen = "";
            this.stylusSeen = true;
            if (this.editor.input !== "keyboard" && !(this.touch.matches && this.formatOpen))
              this.toolbox.show();
          } else if (event.pointerType === "touch" && !this.drawMode) {
            delete root.dataset.pen;
          }
        },
        true,
      );
    }

    listenForTaps((fingers) => {
      if (
        this.penFirst ||
        this.paper.inert ||
        this.scroll.inert ||
        this.toolbox.root.hidden ||
        !this.editor.writable
      )
        return;
      if (fingers === 2) this.editor.undo();
      else if (fingers === 3) this.editor.redo();
    });

    new ResizeObserver(() => this.dress()).observe(this.editor.root);
    new ResizeObserver(() => {
      if (this.isDay) this.placeWeekArrows();
      const active = document.activeElement;
      if (active && this.head.root.contains(active)) active.scrollIntoView({ block: "nearest" });
      else this.editor.caret.reveal();
    }).observe(this.scroll);
  }

  private onPaste(event: ClipboardEvent): void {
    const { target } = event;
    const field = target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement;
    if (event.defaultPrevented || !this.editor.writable) return;
    if (!field || this.editor.root.contains(target)) this.incoming.paste(event);
  }

  /** What ⌘ or Ctrl does together with a key, or with ⇧ and that key. */
  private readonly commands: Readonly<Record<string, () => void>> = {
    n: () => this.createNote(),
    f: () => {
      if (this.mode !== "notes") this.switchMode("notes");
      if (this.sidebarCollapsed) this.setSidebarCollapsed(false);
      this.sidebar.focusSearch();
    },
    F: () => this.setFormatOpen(!this.formatOpen),
    "\\": () => this.setSidebarCollapsed(!this.sidebarCollapsed),
    D: () => this.selectLeaf(`day:${this.today}`, true),
  };

  private onGlobalKey(event: KeyboardEvent): void {
    if (composingKey(event) || this.slash.handleKey(event)) return;
    const { key } = event;
    const command = (event.metaKey || event.ctrlKey) && !event.altKey;
    const run = command && this.commands[event.shiftKey ? key.toUpperCase() : key.toLowerCase()];
    if (run) run();
    else if (key !== "Escape" || !this.back()) return;
    event.preventDefault();
  }

  /** Goes back by one step. Says no when there is none, or when what is open does it itself. */
  private back(): boolean {
    if (this.openPicker || document.querySelector(".lightbox")) return false;
    if (this.overlaySidebar && !this.sidebarCollapsed) this.setSidebarCollapsed(true);
    else if (this.editor.hand.unchoose()) return true;
    else if (this.drawMode) this.setDrawMode(false);
    else if (this.formatOpen) this.setFormatOpen(false);
    else if (this.host.close) this.host.close();
    else return false;
    return true;
  }

  private get penPaper(): boolean {
    return !!this.host.ink && document.documentElement.dataset.paper === "on";
  }

  private get penFirst(): boolean {
    return this.penPaper || this.host.ink?.penFirst === true;
  }

  private get overlaySidebar(): boolean {
    return this.narrow || this.penPaper;
  }

  onResize(): void {
    const narrow = narrowLayout(this.penPaper);
    if (narrow !== this.narrow) {
      if (!narrow) this.mode = this.isDay ? "calendar" : "notes";
      this.narrow = narrow;
      this.sidebarCollapsed = this.overlaySidebar || this.userCollapsedSidebar;
      this.shell.dataset.resizing = "true";
      requestAnimationFrame(() => {
        delete this.shell.dataset.resizing;
      });
    }
    this.syncLayout();
  }

  private syncLayout(): void {
    this.syncInput();
    const narrow = this.narrow;
    const tablet = !narrow && this.penPaper;
    const tucked =
      this.toolbox.collapsed &&
      !this.toolbox.root.hidden &&
      (tablet || this.drawMode || this.editor.input === "handwriting");
    this.shell.toggleAttribute("data-pen-tablet", tablet);
    this.shell.toggleAttribute("data-tucked", tucked);
    if (tablet && this.head.root.parentElement === this.sheetInner) {
      this.chrome.inlineHeading(this.head.root);
    } else if (!tablet && this.head.root.parentElement !== this.sheetInner) {
      this.sheetInner.prepend(this.head.root);
    }
    if (!tucked && (tablet || narrow || this.touch.matches))
      this.chrome.inlineToggle(this.toolbox.toggle);
    else if (this.toolbox.toggle.parentElement !== this.toolbox.root)
      this.toolbox.root.append(this.toolbox.toggle);
    const bottom = tablet && this.toolsAtBottom;
    const anchor = bottom ? this.week.root : this.scroll;
    if (this.toolbox.root.nextElementSibling !== anchor) anchor.before(this.toolbox.root);
    this.toolbox.root.toggleAttribute("data-bottom", bottom);
    this.shell.dataset.narrow = String(narrow);
    this.shell.dataset.sidebar = this.sidebarCollapsed ? "closed" : "open";
    if (!this.sidebarCollapsed && this.sidebar.root.inert) this.drawSidebar();
    this.sidebar.root.inert = this.sidebarCollapsed;
    this.dismissSidebar.hidden = !tablet || this.sidebarCollapsed;
    this.paper.inert = this.overlaySidebar && !this.sidebarCollapsed;
    this.chrome.setSidebarCollapsed(this.sidebarCollapsed);
    this.chrome.setBackTitle(this.mode);
    this.overlayChanged();
  }

  private setSidebarCollapsed(collapsed: boolean): void {
    this.sidebarCollapsed = collapsed;
    if (!this.overlaySidebar) this.userCollapsedSidebar = collapsed;
    this.syncLayout();
  }

  private setFormatOpen(open: boolean): void {
    if (open && (this.penFirst || this.touch.matches) && this.drawMode) this.setDrawMode(false);
    this.formatOpen = open;
    this.chrome.setFormatOpen(open);
    this.syncInput();
    if (!this.penFirst && this.touch.matches) {
      if (open) this.toolbox.hide();
      else if (this.stylusSeen) this.toolbox.show();
    }
    if (open && this.penFirst) this.editor.focusEnd();
    if (open) this.chrome.setActiveKind(this.editor.activeKind());
  }

  private syncInput(): void {
    const input = this.penFirst ? (this.formatOpen ? "keyboard" : "handwriting") : "mixed";
    if (input === this.editor.input) return;
    this.shell.toggleAttribute("data-handwriting", input === "handwriting");
    this.chrome.useKeyboard(this.penFirst);
    this.head.editable = input !== "handwriting";
    this.editor.input = input;
    if (input === "keyboard") this.toolbox.hide();
    else this.toolbox.show();
    this.pen?.update();
  }

  private setDrawMode(on: boolean): void {
    if (on && (this.penFirst || this.touch.matches) && this.formatOpen) this.setFormatOpen(false);
    this.drawMode = on;
    this.editor.hand.drawWithPointer = on;
    this.chrome.setDrawMode(on);
    document.documentElement.toggleAttribute("data-draw", on);
    if (on) {
      const active = document.activeElement;
      if (this.touch.matches && active instanceof HTMLElement && active.isContentEditable)
        active.blur();
      this.toolbox.expand();
    } else if (!this.stylusSeen) {
      this.toolbox.hide();
    }
    this.pen?.update();
  }

  /** The page that shows. */
  private get leaf(): string {
    return this.editor.leaf;
  }

  private get page(): PageEntry | undefined {
    return this.book.page(this.leaf);
  }

  private get isDay(): boolean {
    return this.leaf.startsWith("day:");
  }

  private get day(): string {
    return this.isDay ? this.leaf.slice(4) : this.today;
  }

  private drawSidebar(): void {
    const { mode, today, leaf } = this;
    if (!this.sidebarCollapsed) this.sidebar.draw({ mode, today, leaf });
  }

  private switchMode(next: RailMode): void {
    if (next === this.mode) return;
    this.mode = next;
    const calendar = next === "calendar";
    const [first] = this.book.pages;
    if (this.overlaySidebar || calendar === this.isDay) this.drawSidebar();
    else if (calendar) this.selectLeaf(this.lastDayLeaf);
    else if (this.book.page(this.lastNoteLeaf)) this.selectLeaf(this.lastNoteLeaf);
    else if (first) this.selectLeaf(`page:${first.id}`);
    else this.createNote();
  }

  private opened(replaced: boolean): void {
    if (replaced) {
      this.contextMenu.hide(false);
      this.openPicker?.hidePopover();
      this.said.quiet();
    }
    if (this.openedOnce) this.listed();
    else this.goToFirst();
    this.openedOnce = true;
  }

  private listed(): void {
    if (this.isDay || this.page) this.draw();
    else this.goToFirst();
  }

  private changed(leaf: string): void {
    if (leaf === this.leaf) this.draw();
    else this.drawAround();
  }

  private goToFirst(): void {
    const [page] = this.book.pages;
    this.goTo(page ? `page:${page.id}` : `day:${this.today}`);
  }

  /** Shows a page, and the list that it stands in. */
  private goTo(leaf: string): void {
    this.mode = leaf.startsWith("day:") ? "calendar" : "notes";
    this.draw(leaf);
  }

  /** Shows a page, or the same one, as it is now, and everything that says something about it. */
  private draw(leaf = this.leaf): void {
    const { leaf: left } = this;
    const turned = leaf !== left;
    if (turned && this.penFirst && this.formatOpen) this.setFormatOpen(false);
    if (turned && this.penPaper) this.positions.set(left, this.scroll.scrollTop);
    const writable = this.book.has(leaf);
    const page = this.book.page(leaf);
    const day = leaf.slice(4);
    this.editor.show(leaf, this.book.body(leaf), {
      name: page ? page.name || say("New note") : say("Days"),
      kind: page?.kind ?? "days",
      hint: this.hint(page, day),
      writable,
      day: page ? dayOf(new Date(page.createdAt || Date.now())) : day,
    });
    if (turned) {
      this.book.drafts.flush(left);
      if (page) this.lastNoteLeaf = leaf;
      else this.lastDayLeaf = leaf;
    }
    this.drawHead();
    this.drawAround();
    if (turned) this.turn(left !== "");
    const place = this.positions.get(leaf);
    if (writable && place) {
      this.scroll.scrollTop = place;
      this.positions.delete(leaf);
    }
    this.chrome.setBackTitle(this.mode);
    this.updateMeta();
    this.dress();
    this.settled();
    this.pen?.update();
    this.said.rest();
    if (writable && this.wantsFocus) this.focus();
  }

  /** What stands on a page while it is empty. */
  private hint(page: PageEntry | undefined, day: string): string {
    if (page?.kind === "copy") return say("New prompt");
    if (page) return say("Start writing, or type / for blocks…");
    return day === this.today
      ? say("What is today for? Type / for formatting…")
      : say("What is this day for?");
  }

  /** Begins a page that was turned at its top. */
  private turn(moves: boolean): void {
    this.gallery.root.hidePopover();
    this.editor.writing.resetRunway();
    this.answers.show(this.leaf);
    this.pen?.refresh();
    this.scroll.scrollTop = 0;
    this.bubble.hide();
    this.slash.hide();
    this.chrome.wake();
    const now = performance.now();
    const quick = now - this.turnedAt < TURNS_FOR;
    this.turnedAt = now;
    this.turning?.cancel();
    this.turning = undefined;
    const { motion, paper } = document.documentElement.dataset;
    if (!moves || quick || this.still.matches || motion === "reduce" || paper === "on") return;
    this.turning = this.scroll.animate(
      [
        { opacity: 0, translate: "0 4px" },
        { opacity: 1, translate: "0 0" },
      ],
      TURN,
    );
  }

  private drawHead(): void {
    const { page, day } = this;
    if (page) this.head.page(page, this.book.categories);
    else {
      this.head.date(day, day === this.today);
      this.placeWeekArrows();
    }
  }

  /** What shows of a page beside it: its line in the list, and the mark under its day. */
  private drawAround(): void {
    this.drawSidebar();
    this.drawWeek();
  }

  private updateMeta(): void {
    const { page, day } = this;
    const written = page ? page.updatedAt || page.createdAt : 0;
    const today = day === this.today ? say("Today") : day;
    this.chrome.updateMeta({
      isDay: !page,
      isPrompt: page?.kind === "copy",
      pinned: page?.pinned === true,
      stamp: page ? formatShortTime(written, this.today) || say("Just now") : today,
      created: formatFullDateTime(page?.createdAt ?? 0),
      updated: formatFullDateTime(written),
      ...countWords(this.editor.lines),
    });
  }

  private focus(): void {
    this.wantsFocus = false;
    if (this.head.focusEmptyName()) return;
    const { text, ink } = this.book.body(this.leaf);
    if (!text.trim() && !Object.keys(ink).length) this.editor.focusStart();
  }

  private wrote(): void {
    const { leaf, markdown: text, inks: ink, files } = this.editor;
    const typing = this.book.body(leaf).text !== text;
    this.book.edited(leaf, { text, ink, files });
    if (typing) {
      this.dress();
      this.updateMeta();
      this.pen?.update();
    }
    this.settled();
    this.around.in(AROUND_WITHIN);
  }

  private settled(): void {
    this.toolbox.setPaper(this.editor.activePaper());
    this.toolbox.history(this.editor.canUndo, this.editor.canRedo);
  }

  private selectLeaf(leaf: string, focus = false): void {
    const { leaf: left } = this;
    if (leaf !== left) this.wantsFocus = focus && !this.penFirst;
    if (this.overlaySidebar) this.setSidebarCollapsed(true);
    this.goTo(leaf);
    if (leaf !== left) this.sweep(left);
  }

  /** Takes away a note that nobody wrote on. */
  private sweep(leaf: string): void {
    const page = this.book.page(leaf);
    const { text, ink, files } = this.book.body(leaf);
    if (!page || !this.book.isLoaded(leaf) || page.name.trim() || text.trim()) return;
    if (Object.keys({ ...ink, ...files }).length) return;
    if (leaf === this.leaf) this.goTo(`day:${this.today}`);
    this.book.remove(leaf);
  }

  private add(page: PageEntry, at?: number): boolean {
    if (this.book.pages.length < MOST_PAGES) return this.book.add([page], at);
    this.said.tell(noRoom());
    return false;
  }

  private createNote(): void {
    const page = blankPage({ category: this.sidebar.activeCategory });
    if (!this.add(page)) return;
    this.selectLeaf(`page:${page.id}`, true);
    if (!this.penFirst) requestAnimationFrame(() => this.head.focusName());
  }

  private async removePage(leaf: string): Promise<void> {
    // Everything that Undo brings back has to be here first.
    const whole =
      (await this.book.read(leaf)) &&
      (await this.book.files.take(Object.keys(this.book.body(leaf).files)));
    const at = this.book.pages.findIndex((page) => `page:${page.id}` === leaf);
    if (at < 0 || this.shell.inert) return;
    if (!whole) {
      this.said.tell(say("Could not load the note. Try again."));
      return;
    }
    if (leaf === this.leaf) {
      const next = this.book.pages[at + 1] ?? this.book.pages[at - 1];
      this.goTo(next ? `page:${next.id}` : `day:${this.today}`);
    }
    const again = { ...this.book.pages[at]!, id: crypto.randomUUID() };
    const body = this.book.body(leaf);
    this.book.remove(leaf);
    this.said.tell(say("Note removed"), {
      label: say("Undo"),
      run: () => {
        if (!this.add(again, at)) return;
        this.book.write(`page:${again.id}`, body);
        this.selectLeaf(`page:${again.id}`);
      },
    });
  }

  /** Follows the clock. Says which page to show, because that of today goes on to the next day. */
  private turnDay(): string {
    const onToday = this.leaf === `day:${this.today}`;
    this.today = dayOf(new Date());
    clearTimeout(this.midnight);
    this.midnight = setTimeout(
      () => this.checkDay(),
      new Date().setHours(24, 0, 0, 0) - Date.now(),
    );
    return onToday ? `day:${this.today}` : this.leaf;
  }

  private checkDay(): void {
    const { today } = this;
    if (!this.shown) return;
    const leaf = this.turnDay();
    if (this.today === today) return;
    this.book.open(this.today);
    const { activeElement } = document;
    this.wantsFocus =
      leaf !== this.leaf && this.fine.matches && this.editor.root.contains(activeElement);
    this.draw(leaf);
  }

  private runBlockAction(action: InsertAction, stripSlash: boolean): void {
    if (action === "file" || action === "ink") {
      if (stripSlash) this.editor.applyBlock(action, true);
      if (action === "file") this.incoming.pickFiles();
      else this.setDrawMode(true);
      return;
    }
    if (this.editor.input === "handwriting") this.setFormatOpen(true);
    this.editor.applyBlock(action, stripSlash);
    this.chrome.setActiveKind(this.editor.activeKind());
  }

  private updateSelectionUI(): void {
    const { caret } = this.editor;
    this.chrome.setActiveKind(this.editor.activeKind());
    const chosen = caret.selectedText().trim() !== "";
    this.bubble.position(chosen ? caret.selectionRect() : undefined, this.paper);
  }

  /** A menu that sends a note, or what is chosen on it, to an agent, and does more with it. */
  private openMenu(
    at: { x: number; y: number; source?: HTMLElement | undefined },
    heading: string,
    read: () => SharePayload | Promise<SharePayload | undefined>,
    actions: readonly ContextAction[],
  ): void {
    this.contextMenu.show({
      ...at,
      heading,
      targets: this.host.openChat && this.targets,
      onSend: async (target, immediate) => {
        const payload = await read();
        if (payload) await this.outgoing.send(target, payload, immediate);
      },
      actions,
    });
  }

  private openPageMenu(x: number, y: number): void {
    const chosen = this.outgoing.selection || this.rightClickSelection;
    this.rightClickSelection = "";
    this.bubble.hide();
    const payload = chosen ? this.outgoing.selected(chosen) : this.outgoing.note();
    const copy = (label: string): ContextAction => ({
      icon: "copy",
      label,
      run: () => void this.outgoing.copy(payload.text),
    });
    const inline = (label: string, format: InlineFormat): ContextAction => ({
      icon: format === "code" ? "code" : "format",
      label,
      run: () => this.editor.applyInline(format),
    });
    const block = (action: InsertAction): ContextAction => ({
      icon: BLOCKS[action].icon,
      label: BLOCKS[action].title(),
      run: () => this.runBlockAction(action, false),
    });
    this.openMenu(
      { x, y },
      chosen ? say("Send selection to agent") : say("Send note to agent"),
      () => payload,
      chosen
        ? [
            copy(say("Copy")),
            inline(say("Bold"), "bold"),
            inline(say("Italic"), "italic"),
            inline(say("Inline code"), "code"),
          ]
        : [
            copy(say("Copy as Markdown")),
            ...(["open", "table", "code", "ink", "file"] as const).map(block),
          ],
    );
  }

  private openListMenu(leaf: string, x: number, y: number, source?: HTMLElement): void {
    const page = this.book.page(leaf);
    this.book.has(leaf);
    const actions: ContextAction[] = [
      {
        icon: "copy",
        label: say("Copy as Markdown"),
        run: async () => {
          const note = await this.outgoing.read(leaf);
          if (note) await this.outgoing.copy(note.text);
        },
      },
    ];
    if (page)
      actions.push(
        {
          icon: "pin",
          label: page.pinned ? say("Unpin note") : say("Pin note"),
          run: () => this.book.pin(leaf),
        },
        {
          icon: "trash",
          label: say("Remove note"),
          danger: true,
          run: () => void this.removePage(leaf),
        },
      );
    this.openMenu(
      { x, y, source },
      say("Send note to agent"),
      () => this.outgoing.read(leaf),
      actions,
    );
  }

  private placeWeekArrows(): void {
    const compact = this.touch.matches && this.paper.clientWidth < 9 * 48 + 16;
    this.week.placeArrows(compact ? this.head.root : undefined);
  }

  private drawWeek(): void {
    this.week.root.hidden = !this.isDay;
    if (!this.isDay) return;
    this.week.draw(this.day, this.today, (day) => this.book.summary(`day:${day}`)?.title);
  }

  private dress(): void {
    this.margin.draw(!this.editor.tasks);
  }

  /** What the key at a line copies: its words, or on a page of prompts the whole prompt. */
  private thing(line: number): string {
    if (this.editor.tasks) return this.editor.wordsOf(line);
    return blocks(this.editor.lines).findLast((block) => block.name <= line)?.text ?? "";
  }
}
