import {
  type Kind,
  MOST_NAME_CHARS,
  MOST_PAGES,
  type PageEntry,
  type ToNotes,
  type ToView,
} from "@notes/contract";
import { say } from "@notes/words";
import { Book } from "./book";
import { type ContextAction, ContextMenu } from "./contextmenu";
import { dayOf, formatFullDateTime, formatShortTime, mondayOf } from "./dates";
import { button, composingKey, dropZone, isOpen, make } from "./dom";
import { Editor } from "./editor";
import { Gallery } from "./gallery";
import { Handover, type InkHost } from "./handover";
import { Head } from "./head";
import { Incoming, type Source } from "./incoming";
import { blocks, countWords, parse, plainTextOf } from "./lines";
import { Margin } from "./margin";
import { Outgoing, type Sink } from "./outgoing";
import { Said } from "./said";
import { type SharePayload, SharePopover, type ShareTarget } from "./share";
import { type RailMode, Sidebar } from "./sidebar";
import { listenForTaps } from "./taps";
import { BLOCKS, EditorChrome, type InsertAction, SelectionBubble, SlashMenu } from "./toolbar";
import { Toolbox } from "./toolbox";
import { Week } from "./week";

export interface Host extends Source, Sink {
  readonly overlay?: ((open: boolean) => void) | undefined;
  readonly ink?: InkHost | undefined;
  readonly newSession?: (() => void) | undefined;
  readonly share?: ((payload: SharePayload) => void) | undefined;
  readonly openUrl?: ((url: string) => void) | undefined;
}

const LATE_AFTER = 2500;
const SIDEBAR_REFRESH = 120;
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
  private activeLeaf = `day:${this.today}`;
  private lastNoteLeaf = "";
  private lastDayLeaf = `day:${this.today}`;
  private openedOnce = false;
  private readonly positions = new Map<string, number>();
  private turning: Animation | undefined;
  private turnedAt = -Infinity;
  private written = false;
  private wantsFocus = false;
  private late = false;
  private sidebarCollapsed = false;
  private userCollapsedSidebar = false;
  private narrow: boolean;
  private formatOpen = false;
  private drawMode = false;
  private toolsAtBottom = false;
  private stylusSeen = false;
  private targets: readonly ShareTarget[] | undefined;
  private rightClickSelection = "";
  private waiting: ReturnType<typeof setTimeout> | undefined;
  private midnight: ReturnType<typeof setTimeout> | undefined;
  private sidebarRefresh: ReturnType<typeof setTimeout> | undefined;

  private readonly host: Host;

  constructor(host: Host, post: (message: ToNotes) => void) {
    this.host = host;
    this.targets = host.send ? [] : undefined;
    this.narrow = narrowLayout(this.penPaper);
    this.sidebarCollapsed = this.overlaySidebar;

    this.book = new Book(post, {
      listed: (replaced) => this.listed(replaced),
      changed: (leaf) => this.changed(leaf),
      arrived: (monday) => {
        if (this.isDayLeaf() && mondayOf(this.activeDay()) === monday) this.showLeaf();
        this.drawSidebar();
      },
      lost: () => this.said.tell(say("That attachment is no longer available to restore.")),
      standing: () => this.said.rest(),
      fileLoaded: (id) => this.editor.refreshFile(id),
      artwork: (message) => this.gallery.take(message),
      searched: (query, leaves) => this.sidebar.searchResult(query, leaves),
    });
    this.said = new Said(this.book, {
      leaf: () => this.activeLeaf,
      late: () => this.late,
      copy: () => void this.outgoing.toClipboard(this.outgoing.buildPayload("note").text),
      discarded: () => this.showLeaf(),
      changed: () => this.pen?.update(),
    });

    this.editor = new Editor({
      changed: () => this.wrote(),
      held: (on) => {
        if (on) this.book.drafts.hold(this.editor.leaf);
        else this.book.drafts.release();
      },
      erased: () => this.toolbox.erased(),
      saveInk: (strokes) => void this.outgoing.saveInk(strokes),
      copied: (line) => void this.outgoing.copy(this.thing(line)),
      getFile: (id) => this.book.files.get(id),
      saveFile: (id, meta) => this.outgoing.saveAttachment(id, meta),
      showFile: this.host.showFile ? (path) => void this.outgoing.showAttachment(path) : undefined,
      attachFiles: (files) => void this.book.transfer(this.incoming.attachBrowserFiles(files)),
      linkClicked: (url) => {
        if (this.host.openUrl) this.host.openUrl(url);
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
      changed: (leaf) => this.changed(leaf),
      imported: (leaf) => {
        if (!this.shell.inert && this.book.page(leaf)) this.selectLeaf(leaf, false);
      },
    });
    this.outgoing = new Outgoing(this.book, this.editor, this.paper, host, (words) =>
      this.said.tell(words),
    );

    this.margin = new Margin(this.editor, {
      toggled: (line) => this.editor.toggle(line),
      copied: (text, key) => void this.outgoing.copy(text, key),
    });

    this.sidebar = new Sidebar({
      close: () => this.setSidebarCollapsed(true),
      modeChanged: (mode) => this.switchMode(mode),
      picked: (leaf) => this.selectLeaf(leaf, this.fine.matches),
      created: (category) => this.createNote("notes", category),
      pinned: (id) => this.togglePin(id),
      removed: (id) => void this.removePage(id),
      addCategory: (name) => this.addCategory(name),
      removeCategory: (name) => this.removeCategory(name),
      importMarkdown: () => void this.book.transfer(this.incoming.triggerImportMarkdown()),
      droppedMarkdown: (files) => void this.book.transfer(this.incoming.importMarkdownFiles(files)),
      contextMenu: (leaf, x, y, source) => this.openSidebarContextMenu(leaf, x, y, source),
      searched: (query) => this.book.search(query),
      queryChanged: (query) => this.editor.setSearchQuery(query),
    });

    this.chrome = new EditorChrome(
      {
        toggleSidebar: () => this.setSidebarCollapsed(!this.sidebarCollapsed),
        newNote: () => this.createNote("notes", this.sidebar.activeCategory),
        toggleFormatBar: () => this.setFormatOpen(!this.formatOpen),
        toggleDrawMode: () => this.setDrawMode(!this.drawMode),
        toolsAtBottom: () =>
          this.penPaper && !this.narrow && !this.formatOpen ? this.toolsAtBottom : undefined,
        moveTools: () => {
          this.toolsAtBottom = !this.toolsAtBottom;
          this.syncLayout();
        },
        attachFile: () => void this.book.transfer(this.incoming.triggerFilePick()),
        togglePin: () => {
          const page = this.activePage();
          if (page) this.togglePin(page.id);
        },
        togglePromptMode: () => this.togglePromptMode(),
        deleteNote: () => {
          const page = this.activePage();
          if (page) void this.removePage(page.id);
        },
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
      getPayload: (scope) => this.outgoing.buildPayload(scope),
      hasSelection: () => this.outgoing.currentSelectedText().trim() !== "",
      targets: () => this.targets,
      newSession: host.newSession,
      hasInk: () => this.editor.writing.ink.strokes.length > 0,
      inkOnly: () => this.inkOnly,
      saveInk: () => void this.outgoing.saveInk(this.editor.writing.ink.strokes),
      sendToTarget: (target, payload) => void this.outgoing.sendToTarget(target, payload),
      copyMarkdown: (payload) => void this.outgoing.copy(payload.text),
      copyPlain: (payload) => void this.outgoing.copy(payload.plainText),
      exportMarkdown: (payload) => this.outgoing.exportPayload(payload),
      ...(host.share ? { systemShare: (payload) => host.share?.(payload) } : {}),
    });

    this.week = new Week({ picked: (day) => this.selectLeaf(`day:${day}`, this.fine.matches) });

    this.gallery = new Gallery({
      target: () => {
        const surface = this.editor.artworkTarget();
        return { surface, replace: !!(surface && this.editor.inks[surface]?.sketch) };
      },
      request: (number, id) => this.book.artwork(number, id),
      place: (surface, item, data) => this.incoming.fromCanvas(surface, item, data),
      remove: (surface) => this.editor.illustrate(surface, undefined),
      selectedText: () => this.outgoing.currentSelectedText().trim(),
      noteText: () => this.outgoing.buildPayload("note").plainText,
      targets: () => this.targets ?? [],
      newSession: host.newSession,
      reference: () => {
        const selection = this.editor.hand.selectedStrokes();
        const strokes = selection.length ? selection : this.editor.writing.ink.strokes;
        if (!strokes.length) return;
        return { selected: selection.length > 0, load: () => this.outgoing.inkData(strokes) };
      },
      draft: host.send
        ? async (target, payload) => {
            if (!this.targets?.some((candidate) => candidate.id === target.id)) return false;
            try {
              return (await host.send!(target.id, payload)) === true;
            } catch {
              return false;
            }
          }
        : undefined,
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
      selection: () => this.editor.hand.selectedStrokes(),
      painted: (color) => this.editor.hand.paint(color),
      paperChanged: (paper) => this.editor.setPaper(paper),
      undo: () => this.editor.undo(),
      redo: () => this.editor.redo(),
    });

    this.head = new Head({
      renamed: (name) => this.rename(name),
      named: () => this.editor.focusStart(),
      setCategory: (category) => this.setActiveCategory(category),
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
          covered: () => this.covered,
        })
      : undefined;
    if (this.pen || this.touch.matches) this.chrome.useFingerTool();
    if (this.pen) {
      this.stylusSeen = true;
      this.toolbox.show();
    }
    this.syncLayout();
    this.draw();
  }

  setTargets(targets: readonly ShareTarget[]): void {
    this.targets = this.host.send || targets.length ? targets : undefined;
    this.sharePopover.refresh();
    this.gallery.refresh();
  }

  take(message: ToView): void {
    this.book.take(message);
  }

  afterSaves(done: () => void): void {
    this.book.afterSaves(done);
  }

  show(): void {
    this.outgoing.stay();
    const today = dayOf(new Date());
    if (today !== this.today) {
      if (this.activeLeaf === `day:${this.today}`) this.activeLeaf = `day:${today}`;
      this.today = today;
    }
    this.book.open(this.today);
    this.pen?.resume();
    this.shell.inert = false;
    document.documentElement.dataset.shown = "";
    this.overlayChanged();
    this.wantsFocus = this.fine.matches && !this.penFirst;
    this.late = false;
    this.said.rest();
    this.draw();
    clearTimeout(this.waiting);
    this.waiting = setTimeout(() => {
      this.late = !this.book.ready;
      this.said.rest();
    }, LATE_AFTER);
    this.awaitMidnight();
  }

  reopen(): void {
    if (document.documentElement.dataset.shown !== undefined) this.book.open(this.today);
  }

  cancelPen(): void {
    this.editor.hand.penCancel();
  }

  hide(): void {
    this.cancelPen();
    clearTimeout(this.waiting);
    clearTimeout(this.midnight);
    clearTimeout(this.sidebarRefresh);
    this.sidebarRefresh = undefined;
    if (this.penFirst && this.formatOpen) this.setFormatOpen(false);
    if (this.sweep(this.activeLeaf)) this.activeLeaf = `day:${this.today}`;
    this.contextMenu.hide();
    this.openPicker?.hidePopover();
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
      this.incoming.fileInput,
      this.incoming.mdInput,
      ...this.popovers,
      this.contextMenu.root,
    );

    this.scroll.addEventListener("scroll", () => this.contextMenu.hide(), { passive: true });
    this.scroll.addEventListener(
      "pointerdown",
      (event) => {
        if (event.button === 2) {
          this.rightClickSelection = this.outgoing.currentSelectedText();
        }
      },
      true,
    );
    this.scroll.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      if (this.editor.input === "handwriting" && event.pointerType === "touch") return;
      this.openEditorContextMenu(event.clientX, event.clientY);
    });
    document.addEventListener("paste", (event) => this.incoming.onDocumentPaste(event));
    document.addEventListener("visibilitychange", () => this.turnDay());
    addEventListener("focus", () => this.turnDay());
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
        if (files.length) void this.book.transfer(this.incoming.attachBrowserFiles(files));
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
      if (this.isDayLeaf()) this.placeWeekArrows();
      const active = document.activeElement;
      if (active && this.head.root.contains(active)) active.scrollIntoView({ block: "nearest" });
      else this.editor.caret.reveal();
    }).observe(this.scroll);
  }

  private onGlobalKey(event: KeyboardEvent): void {
    if (composingKey(event)) return;
    if (this.slash.handleKey(event)) return;

    const command = event.metaKey || event.ctrlKey;
    const key = event.key.toLowerCase();

    if (command && !event.altKey) {
      if (key === "n" && !event.shiftKey) {
        event.preventDefault();
        this.createNote("notes", this.sidebar.activeCategory);
        return;
      }
      if (key === "f" && !event.shiftKey) {
        event.preventDefault();
        if (this.mode !== "notes") this.switchMode("notes");
        if (this.sidebarCollapsed) this.setSidebarCollapsed(false);
        this.sidebar.focusSearch();
        return;
      }
      if (key === "f" && event.shiftKey) {
        event.preventDefault();
        this.setFormatOpen(!this.formatOpen);
        return;
      }
      if (event.key === "\\") {
        event.preventDefault();
        this.setSidebarCollapsed(!this.sidebarCollapsed);
        return;
      }
      if (key === "d" && event.shiftKey) {
        event.preventDefault();
        this.mode = "calendar";
        this.selectLeaf(`day:${this.today}`, true);
        return;
      }
    }

    if (event.key !== "Escape") return;
    if (this.openPicker || document.querySelector(".lightbox")) return;
    if (this.overlaySidebar && !this.sidebarCollapsed) {
      event.preventDefault();
      this.setSidebarCollapsed(true);
    } else if (this.editor.hand.unchoose()) {
      event.preventDefault();
    } else if (this.drawMode) {
      event.preventDefault();
      this.setDrawMode(false);
    } else if (this.formatOpen) {
      event.preventDefault();
      this.setFormatOpen(false);
    } else if (this.host.close) {
      event.preventDefault();
      this.host.close();
    }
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
      if (!narrow) this.mode = this.isDayLeaf() ? "calendar" : "notes";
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
    this.shell.toggleAttribute("data-pen-tablet", tablet);
    if (tablet && this.head.root.parentElement === this.sheetInner) {
      this.chrome.inlineHeading(this.head.root);
    } else if (!tablet && this.head.root.parentElement !== this.sheetInner) {
      this.sheetInner.prepend(this.head.root);
    }
    if (tablet || narrow || this.touch.matches) this.chrome.inlineToggle(this.toolbox.toggle);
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
    this.chrome.setBackTitle(this.mode === "calendar" ? say("Calendar") : say("Notes"));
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
      if (
        this.touch.matches &&
        document.activeElement instanceof HTMLElement &&
        document.activeElement.isContentEditable
      ) {
        document.activeElement.blur();
      }
      this.toolbox.expand();
    } else if (!this.stylusSeen) {
      this.toolbox.hide();
    }
    this.pen?.update();
  }

  private isDayLeaf(): boolean {
    return this.activeLeaf.startsWith("day:");
  }

  private activeDay(): string {
    return this.isDayLeaf() ? this.activeLeaf.slice(4) : this.today;
  }

  private activePage(): PageEntry | undefined {
    if (this.isDayLeaf()) return undefined;
    const id = this.activeLeaf.slice(5);
    return this.book.pages.find((p) => p.id === id);
  }

  private kind(): Kind | "days" {
    return this.isDayLeaf() ? "days" : (this.activePage()?.kind ?? "notes");
  }

  private draw(): void {
    this.drawSidebar();
    this.drawHead();
    this.showLeaf();
  }

  private scheduleSidebar(): void {
    if (this.sidebarCollapsed || this.sidebarRefresh !== undefined) return;
    this.sidebarRefresh = setTimeout(() => {
      this.sidebarRefresh = undefined;
      this.drawSidebar();
    }, SIDEBAR_REFRESH);
  }

  private drawSidebar(): void {
    clearTimeout(this.sidebarRefresh);
    this.sidebarRefresh = undefined;
    if (this.sidebarCollapsed) return;
    this.sidebar.draw({
      mode: this.mode,
      today: this.today,
      activeLeaf: this.activeLeaf,
      pages: this.book.pages,
      categories: this.allCategories(),
      days: this.book.days,
      bodyOf: (leaf) => {
        const preview = this.book.preview(leaf);
        if (preview) return { ...preview, text: `${preview.title}\n${preview.preview}` };
        const body = this.book.body(leaf);
        return {
          text: body.text,
          hasInk: Object.keys(body.ink).length > 0,
          hasFiles: Object.keys(body.files).length > 0,
        };
      },
    });
  }

  private allCategories(): string[] {
    const set = new Set<string>(this.book.categories);
    for (const p of this.book.pages) {
      if (p.category) set.add(p.category);
    }
    return [...set];
  }

  private switchMode(next: RailMode): void {
    if (next === this.mode) return;
    this.mode = next;
    if (this.overlaySidebar) {
      this.drawSidebar();
      return;
    }
    if (next === "calendar") {
      if (!this.isDayLeaf()) {
        const target = this.lastDayLeaf || `day:${this.today}`;
        this.selectLeaf(target, false);
        return;
      }
    } else if (this.isDayLeaf()) {
      const remembered =
        this.lastNoteLeaf && this.book.pages.some((p) => `page:${p.id}` === this.lastNoteLeaf)
          ? this.lastNoteLeaf
          : undefined;
      const first = this.book.pages[0] ? `page:${this.book.pages[0].id}` : undefined;
      const target = remembered ?? first;
      if (target) {
        this.selectLeaf(target, false);
        return;
      }
      this.createNote("notes", this.sidebar.activeCategory);
      return;
    }
    this.drawSidebar();
  }

  private listed(replaced = false): void {
    this.late = false;
    if (replaced) {
      this.contextMenu.hide(false);
      this.openPicker?.hidePopover();
      this.said.quiet();
    } else this.said.rest();
    if (!this.openedOnce || (!this.isDayLeaf() && !this.activePage())) {
      this.openedOnce = true;
      const first = this.book.pages[0];
      if (first) {
        this.activeLeaf = `page:${first.id}`;
        this.lastNoteLeaf = this.activeLeaf;
        this.mode = "notes";
      } else {
        this.activeLeaf = `day:${this.today}`;
        this.mode = "calendar";
      }
    } else if (this.isDayLeaf() && !(this.overlaySidebar && !this.sidebarCollapsed)) {
      this.mode = "calendar";
    }
    if (this.isDayLeaf()) this.book.week(mondayOf(this.activeDay()));
    this.draw();
  }

  private changed(leaf: string): void {
    if (leaf === this.activeLeaf) this.showLeaf();
    else if (leaf.startsWith("day:")) this.drawWeek();
    this.drawSidebar();
  }

  private showLeaf(): void {
    const leaf = this.activeLeaf;
    const shown = this.editor.leaf;
    const turned = leaf !== shown;
    if (this.penFirst && this.formatOpen && turned) this.setFormatOpen(false);
    if (this.penPaper && shown && turned && this.scroll.scrollTop > 0) {
      this.positions.set(shown, this.scroll.scrollTop);
      if (this.positions.size > 32) this.positions.delete(this.positions.keys().next().value!);
    }
    const body = this.book.body(leaf);
    const kind = this.kind();
    const here = this.book.has(leaf);
    const { root } = this.editor;
    const hints = {
      days:
        this.activeDay() === this.today
          ? say("What is today for? Type / for formatting…")
          : say("What is this day for?"),
      copy: say("New prompt"),
      notes: say("Start writing, or type / for blocks…"),
    };
    root.dataset.kind = kind;
    root.style.setProperty("--hint", JSON.stringify(hints[kind]));
    this.editor.label = this.isDayLeaf() ? say("Days") : this.activePage()?.name || say("New note");
    this.editor.writable = here;
    this.editor.tasks = kind !== "copy";
    const created = this.activePage()?.createdAt;
    this.editor.paperDay = created ? dayOf(new Date(created)) : this.activeDay();
    this.editor.show(leaf, {
      lines: parse(body.text, this.editor.tasks),
      inks: body.ink,
      files: body.files,
    });
    if (turned) {
      this.gallery.root.hidePopover();
      this.scroll.scrollTop = 0;
      this.bubble.hide();
      this.slash.hide();
      this.chrome.wake();
      const now = performance.now();
      const quick = now - this.turnedAt < TURNS_FOR;
      this.turnedAt = now;
      this.turning?.cancel();
      this.turning = undefined;
      if (
        shown &&
        !quick &&
        !this.still.matches &&
        document.documentElement.dataset.motion !== "reduce" &&
        document.documentElement.dataset.paper !== "on"
      ) {
        this.turning = this.scroll.animate(
          [
            { opacity: 0, translate: "0 4px" },
            { opacity: 1, translate: "0 0" },
          ],
          TURN,
        );
      }
    }
    if (here && this.positions.has(leaf)) {
      this.scroll.scrollTop = this.positions.get(leaf)!;
      this.positions.delete(leaf);
    }
    this.written = !!body.text.trim() || Object.keys(body.ink).length > 0;
    this.chrome.setBackTitle(this.mode === "calendar" ? say("Calendar") : say("Notes"));
    this.updateMeta();
    this.dress();
    this.drawWeek();
    this.settled();
    this.pen?.update();
    this.said.rest();
    if (here && this.wantsFocus) this.focus();
  }

  private updateMeta(): void {
    const counts = countWords(this.editor.lines);
    const page = this.activePage();
    if (page) {
      const updatedTs = page.updatedAt || page.createdAt;
      const stamp = updatedTs ? formatShortTime(updatedTs, this.today) : say("Just now");
      this.chrome.updateMeta({
        isDay: false,
        isPrompt: page.kind === "copy",
        pinned: page.pinned,
        stamp,
        created: page.createdAt ? formatFullDateTime(page.createdAt) : "",
        updated: updatedTs ? formatFullDateTime(updatedTs) : "",
        words: counts.words,
        chars: counts.chars,
      });
    } else {
      const day = this.activeDay();
      this.chrome.updateMeta({
        isDay: true,
        isPrompt: false,
        pinned: false,
        stamp: day === this.today ? say("Today") : day,
        created: "",
        updated: "",
        words: counts.words,
        chars: counts.chars,
      });
    }
  }

  private focus(): void {
    this.wantsFocus = false;
    if (!this.head.focusEmptyName()) {
      const body = this.book.body(this.activeLeaf);
      if (!body.text.trim() && !Object.keys(body.ink).length) this.editor.focusStart();
    }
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
    this.scheduleSidebar();
    const written = !!text.trim() || Object.keys(ink).length > 0;
    if (written !== this.written) {
      this.written = written;
      this.drawWeek();
    }
  }

  private settled(): void {
    this.toolbox.setPaper(this.editor.activePaper());
    this.toolbox.history(this.editor.canUndo, this.editor.canRedo);
  }

  private selectLeaf(leaf: string, focus: boolean): void {
    if (leaf === this.activeLeaf) {
      if (this.overlaySidebar && !this.sidebarCollapsed) this.setSidebarCollapsed(true);
      return;
    }
    const left = this.activeLeaf;
    this.book.drafts.flush(left);
    this.activeLeaf = leaf;
    if (leaf.startsWith("day:")) {
      this.mode = "calendar";
      this.lastDayLeaf = leaf;
      this.book.week(mondayOf(leaf.slice(4)));
    } else {
      this.mode = "notes";
      this.lastNoteLeaf = leaf;
    }
    this.sweep(left);
    this.wantsFocus = focus && !this.penFirst;
    if (this.overlaySidebar) this.setSidebarCollapsed(true);
    this.draw();
  }

  private createNote(kind: Kind, category = ""): void {
    const { pages } = this.book;
    if (pages.length >= MOST_PAGES) {
      this.said.tell(
        say(
          "Your notebook has the most pages that it can have ({most}). Remove a page to make a new one.",
          { most: MOST_PAGES },
        ),
      );
      return;
    }
    const now = Date.now();
    const id = crypto.randomUUID();
    const entry: PageEntry = {
      id,
      name: "",
      kind,
      createdAt: now,
      updatedAt: now,
      pinned: false,
      category,
    };
    this.mode = "notes";
    if (this.book.add([entry])) {
      this.selectLeaf(`page:${id}`, true);
      if (!this.penFirst) requestAnimationFrame(() => this.head.focusName());
    }
  }

  private addCategory(name: string): void {
    const cats = this.allCategories();
    if (cats.includes(name)) return;
    if (this.book.list(this.book.pages, { categories: [...cats, name] })) {
      this.drawSidebar();
      this.drawHead();
    }
  }

  private removeCategory(name: string): void {
    const nextCats = this.allCategories().filter((c) => c !== name);
    const nextPages = this.book.pages.map((p) =>
      p.category === name ? { ...p, category: "" } : p,
    );
    if (this.book.list(nextPages, { categories: nextCats })) {
      this.drawSidebar();
      this.drawHead();
    }
  }

  private setActiveCategory(category: string): void {
    const page = this.activePage();
    if (!page) return;
    const nextPages = this.book.pages.map((p) => (p.id === page.id ? { ...p, category } : p));
    const nextCats = this.allCategories();
    if (category && !nextCats.includes(category)) nextCats.push(category);
    if (this.book.list(nextPages, { categories: nextCats })) {
      this.drawSidebar();
      this.drawHead();
    }
  }

  private sweep(leaf: string): boolean {
    if (!leaf.startsWith("page:") || !this.book.isLoaded(leaf)) return false;
    const id = leaf.slice(5);
    const page = this.book.pages.find((other) => other.id === id);
    const body = this.book.body(leaf);
    if (
      !page ||
      page.name.trim() ||
      body.text.trim() ||
      Object.keys(body.ink).length > 0 ||
      Object.keys(body.files).length > 0
    ) {
      return false;
    }
    return this.book.list(this.book.pages.filter((other) => other.id !== id));
  }

  private togglePin(id: string): void {
    const pages = this.book.pages.map((p) => (p.id === id ? { ...p, pinned: !p.pinned } : p));
    if (!this.book.list(pages)) return;
    this.drawSidebar();
    this.updateMeta();
  }

  private togglePromptMode(): void {
    const page = this.activePage();
    if (!page) return;
    const nextKind: Kind = page.kind === "copy" ? "notes" : "copy";
    const pages = this.book.pages.map((p) => (p.id === page.id ? { ...p, kind: nextKind } : p));
    if (!this.book.list(pages)) return;
    this.draw();
  }

  private turnDay(): void {
    if (document.documentElement.dataset.shown === undefined) return;
    const today = dayOf(new Date());
    if (today !== this.today) {
      const onToday = this.activeLeaf === `day:${this.today}`;
      this.book.drafts.flush(this.activeLeaf);
      this.today = today;
      this.book.open(today);
      if (onToday) {
        this.wantsFocus = this.fine.matches && this.editor.root.contains(document.activeElement);
        this.activeLeaf = `day:${today}`;
        this.draw();
      } else {
        this.drawSidebar();
      }
    }
    this.awaitMidnight();
  }

  private awaitMidnight(): void {
    clearTimeout(this.midnight);
    const now = new Date();
    const tomorrow = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
    this.midnight = setTimeout(() => this.turnDay(), tomorrow.getTime() - now.getTime());
  }

  private drawHead(): void {
    if (this.isDayLeaf()) {
      const day = this.activeDay();
      this.head.date(day, day === this.today);
      this.placeWeekArrows();
    } else {
      const page = this.activePage();
      this.head.page(page?.id ?? "", page?.name ?? "", page?.category ?? "", this.allCategories());
    }
  }

  private rename(written: string): void {
    const page = this.activePage();
    if (!page) return;
    const name = [...written].slice(0, MOST_NAME_CHARS).join("");
    const now = Date.now();
    const pages = this.book.pages.map((p) =>
      p.id === page.id ? { ...p, name, updatedAt: now, createdAt: p.createdAt || now } : p,
    );
    if (!this.book.list(pages, { typing: true })) return;
    this.editor.label = name || say("New note");
    this.drawSidebar();
  }

  private async removePage(id: string): Promise<void> {
    const leaf = `page:${id}`;
    // Everything that Undo brings back has to be here first.
    const whole =
      (await this.book.read(leaf)) &&
      (await this.book.files.take(Object.keys(this.book.body(leaf).files)));
    const at = this.book.pages.findIndex((other) => other.id === id);
    if (at < 0 || this.shell.inert) return;
    if (!whole) {
      this.said.tell(say("Could not load the note. Try again."));
      return;
    }
    const removed = this.book.pages[at]!;
    const body = this.book.body(leaf);
    const remaining = this.book.pages.toSpliced(at, 1);
    if (!this.book.list(remaining)) return;
    if (this.activeLeaf === leaf) {
      const next = remaining[Math.min(at, remaining.length - 1)];
      this.activeLeaf = next ? `page:${next.id}` : `day:${this.today}`;
    }
    this.draw();
    this.said.tell(say("Note removed"), {
      label: say("Undo"),
      run: () => {
        const restored = { ...removed, id: crypto.randomUUID() };
        if (!this.book.add([restored], at)) return;
        this.book.edited(`page:${restored.id}`, body);
        this.selectLeaf(`page:${restored.id}`, false);
      },
    });
  }

  private runBlockAction(action: InsertAction, stripSlash: boolean): void {
    if (action === "file" || action === "ink") {
      if (stripSlash) this.editor.applyBlock(action, true);
      if (action === "file") void this.book.transfer(this.incoming.triggerFilePick());
      else this.setDrawMode(true);
      return;
    }
    if (this.editor.input === "handwriting") this.setFormatOpen(true);
    this.editor.applyBlock(action, stripSlash);
    this.chrome.setActiveKind(this.editor.activeKind());
  }

  private updateSelectionUI(): void {
    this.chrome.setActiveKind(this.editor.activeKind());
    const rect = this.editor.caret.selectionRect();
    if (rect && this.editor.caret.selectedText().trim()) {
      this.bubble.position(rect, this.paper);
    } else {
      this.bubble.hide();
    }
  }

  private openEditorContextMenu(x: number, y: number): void {
    const selected = (this.outgoing.currentSelectedText() || this.rightClickSelection).trim();
    this.rightClickSelection = "";
    this.bubble.hide();
    if (selected) {
      const payload: SharePayload = {
        title: this.activePage()?.name.trim() || say("Selection"),
        text: selected,
        plainText: plainTextOf(selected),
      };
      this.contextMenu.show({
        x,
        y,
        heading: say("Send selection to agent"),
        targets: this.targets,
        onSend: (target, immediate) =>
          void this.outgoing.sendToTarget(target, { ...payload, immediate }),
        actions: [
          { icon: "copy", label: say("Copy"), run: () => void this.outgoing.copy(selected) },
          { icon: "format", label: say("Bold"), run: () => this.editor.applyInline("bold") },
          { icon: "format", label: say("Italic"), run: () => this.editor.applyInline("italic") },
          { icon: "code", label: say("Inline code"), run: () => this.editor.applyInline("code") },
        ],
      });
      return;
    }

    const payload = this.outgoing.buildPayload("note");
    const blocks = (["open", "table", "code", "ink", "file"] as const).map((action) => ({
      icon: BLOCKS[action].icon,
      label: BLOCKS[action].title(),
      run: () => this.runBlockAction(action, false),
    }));
    this.contextMenu.show({
      x,
      y,
      heading: say("Send note to agent"),
      targets: this.targets,
      onSend: (target, immediate) =>
        void this.outgoing.sendToTarget(target, { ...payload, immediate }),
      actions: [
        {
          icon: "copy",
          label: say("Copy as Markdown"),
          run: () => void this.outgoing.copy(payload.text),
        },
        ...blocks,
      ],
    });
  }

  private openSidebarContextMenu(leaf: string, x: number, y: number, source?: HTMLElement): void {
    const isDay = leaf.startsWith("day:");
    const page = isDay ? undefined : this.book.pages.find((p) => p.id === leaf.slice(5));
    this.book.has(leaf);
    const actions: ContextAction[] = [
      {
        icon: "copy",
        label: say("Copy as Markdown"),
        run: async () => {
          const loaded = await this.outgoing.buildLeafPayload(leaf);
          if (loaded) await this.outgoing.copy(loaded.text);
        },
      },
    ];
    if (page) {
      actions.push(
        {
          icon: "pin",
          label: page.pinned ? say("Unpin note") : say("Pin note"),
          run: () => this.togglePin(page.id),
        },
        {
          icon: "trash",
          label: say("Remove note"),
          danger: true,
          run: () => void this.removePage(page.id),
        },
      );
    }
    this.contextMenu.show({
      x,
      y,
      heading: say("Send note to agent"),
      source,
      targets: this.targets,
      onSend: async (target, immediate) => {
        const loaded = await this.outgoing.buildLeafPayload(leaf);
        if (loaded) await this.outgoing.sendToTarget(target, { ...loaded, immediate });
      },
      actions,
    });
  }

  private get inkOnly(): boolean {
    return this.editor.writing.ink.strokes.length > 0 && !this.editor.markdown.trim();
  }

  private placeWeekArrows(): void {
    const compact = this.touch.matches && this.paper.clientWidth < 9 * 48 + 16;
    this.week.placeArrows(compact ? this.head.root : undefined);
  }

  private drawWeek(): void {
    this.week.root.hidden = !this.isDayLeaf();
    if (!this.isDayLeaf()) return;
    this.week.draw(this.activeDay(), this.today, (day) => {
      const leaf = `day:${day}`;
      const preview = this.book.preview(leaf);
      if (preview) return preview.title;
      const body = this.book.body(leaf);
      if (!body.text.trim()) return Object.keys(body.ink).length ? "" : undefined;
      return (
        parse(body.text).find(
          (line) => line.kind !== "ink" && line.kind !== "file" && line.text.trim(),
        )?.text ?? ""
      );
    });
  }

  private dress(): void {
    this.margin.draw(this.kind() === "copy");
  }

  private thing(line: number): string {
    if (this.kind() !== "copy") return this.editor.wordsOf(line);
    return blocks(this.editor.lines).findLast((block) => block.name <= line)?.text ?? "";
  }
}
