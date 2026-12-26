import type { Target, ToNotes, ToView } from "@notes/contract";
import { say } from "@notes/words";
import { Agents } from "./agents/agents";
import { Answers } from "./agents/answers";
import { SelectionBubble } from "./bars/bubble";
import { Head } from "./bars/head";
import { Said } from "./bars/said";
import { SlashMenu } from "./bars/slash";
import { EditorChrome } from "./bars/toolbar";
import { Toolbox } from "./bars/toolbox";
import { Week } from "./bars/week";
import { Book } from "./book/book";
import { composingKey, dropZone, isOpen, leave, make } from "./dom";
import { Front } from "./front";
import { Incoming, type Source } from "./incoming";
import { Handover, type InkHost } from "./ink/handover";
import { Layout } from "./layout";
import { Outgoing, type Sink } from "./outgoing";
import { Editor } from "./page/editor";
import type { InsertAction } from "./page/formats";
import { blocks, plainTextOf } from "./page/lines";
import { Margin } from "./page/margin";
import { type SharePayload, SharePopover } from "./share";
import { NoteMenu } from "./sidebar/notemenu";
import { Sidebar } from "./sidebar/sidebar";
import { listenForTaps } from "./taps";

export interface Host extends Source, Sink {
  readonly overlay?: ((open: boolean) => void) | undefined;
  readonly ink?: InkHost | undefined;
  readonly newSession?: (() => void) | undefined;
  readonly share?: ((payload: SharePayload) => void) | undefined;
  readonly openUrl?: ((url: string) => void) | undefined;
}

/** The notebook in its window: joins its parts, and hears what the whole window hears. */
export class Sheet {
  private readonly book: Book;
  private readonly editor: Editor;
  private readonly margin: Margin;
  private readonly sidebar: Sidebar;
  private readonly chrome: EditorChrome;
  private readonly bubble: SelectionBubble;
  private readonly slash: SlashMenu;
  private readonly sharePopover: SharePopover;
  private readonly agents: Agents;
  private readonly answers: Answers;
  private readonly noteMenu: NoteMenu;
  private readonly layout: Layout;
  private readonly front: Front;
  private readonly popovers: readonly HTMLElement[];
  private covered = false;
  private readonly week: Week;
  private readonly toolbox: Toolbox;
  readonly pen: Handover | undefined;

  private readonly shell = make("div", "shell");
  private readonly paper = make("main", "paper");
  private readonly scroll = make("div", "scroll");
  private readonly sheetInner = make("div", "sheet-inner");
  private readonly head: Head;
  private readonly said: Said;
  private readonly incoming: Incoming;
  private readonly outgoing: Outgoing;
  private readonly dropOverlay = make("div", "drop-overlay");
  private targets: readonly Target[] = [];
  private lastAsked: string | undefined;

  private readonly host: Host;

  constructor(host: Host, post: (message: ToNotes) => void) {
    this.host = host;

    this.book = new Book(post, {
      opened: (replaced) => {
        if (replaced) {
          this.noteMenu.hide(false);
          this.openPicker?.hidePopover();
          this.said.quiet();
        }
        this.front.opened();
      },
      listed: () => this.front.listed(),
      changed: (leaf) => this.front.changed(leaf),
      lost: () => this.said.tell(say("That attachment is no longer available to restore.")),
      standing: () => this.said.rest(),
      fileLoaded: (id) => this.editor.refreshFile(id),
      targets: (targets, last) => {
        this.targets = targets;
        this.lastAsked = last;
        this.sharePopover.refresh();
        this.agents.refresh();
        this.answers.refresh();
      },
      asked: (asks) => this.answers.take(asks),
      searched: (query, leaves) => this.sidebar.searchResult(query, leaves),
    });
    this.said = new Said(this.book, {
      leaf: () => this.front.leaf,
      copy: () => void this.outgoing.toClipboard(this.outgoing.note().text),
      changed: () => this.pen?.update(),
    });

    this.editor = new Editor({
      changed: () => this.front.wrote(),
      held: (on) => {
        if (on) this.book.drafts.hold(this.front.leaf);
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
        if (!this.shell.inert && this.book.page(leaf)) this.front.select(leaf);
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
      close: () => this.layout.setSidebarCollapsed(true),
      modeChanged: (mode) => this.front.showList(mode),
      picked: (leaf) => this.front.pick(leaf),
      created: () => this.front.create(),
      removed: (leaf) => void this.front.remove(leaf),
      importMarkdown: () => this.incoming.pickNotes(),
      droppedMarkdown: (files) => this.incoming.addNotes(files),
      contextMenu: (leaf, x, y, source) => this.noteMenu.onNote(leaf, { x, y, source }),
      queryChanged: (query) => this.editor.setSearchQuery(query),
    });

    this.chrome = new EditorChrome(
      {
        toggleSidebar: () => this.toggleSidebar(),
        newNote: () => this.front.create(),
        toggleFormatBar: () => this.toggleFormatBar(),
        toggleDrawMode: () => this.layout.setDrawMode(!this.layout.drawMode),
        toolsAtBottom: () => this.layout.toolsAtBottom,
        moveTools: () => this.layout.moveTools(),
        attachFile: () => this.incoming.pickFiles(),
        togglePin: () => this.book.pin(this.front.leaf),
        togglePromptMode: () => {
          const { leaf, page } = this.front;
          this.book.change(leaf, { kind: page?.kind === "copy" ? "notes" : "copy" });
        },
        deleteNote: () => void this.front.remove(this.front.leaf),
      },
      (action) => this.runBlockAction(action, false),
      (fmt) => this.editor.inserts.format(fmt),
    );

    this.bubble = new SelectionBubble(
      (fmt) => {
        this.editor.inserts.format(fmt);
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

    this.noteMenu = new NoteMenu({
      book: this.book,
      editor: this.editor,
      outgoing: this.outgoing,
      targets: () => (host.openChat ? this.targets : undefined),
      insert: (action) => this.runBlockAction(action, false),
      remove: (leaf) => void this.front.remove(leaf),
      changed: () => this.overlayChanged(),
    });

    this.week = new Week({ picked: (day) => this.front.pick(`day:${day}`) });

    this.agents = new Agents({
      drawing: () => {
        const surface = this.editor.inserts.surface;
        return { surface, sketched: !!(surface && this.editor.inks[surface]?.sketch) };
      },
      pictures: () => this.book.pictures(),
      picture: (id) => this.book.picture(id),
      place: (surface, item, data) => this.incoming.fromCanvas(surface, item, data),
      remove: (surface) => this.editor.inserts.illustrate(surface, undefined),
      words: () => {
        const { outgoing } = this;
        const { forAgent } = outgoing.selection ? outgoing.selected() : outgoing.note();
        return plainTextOf(forAgent);
      },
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
      last: () => this.lastAsked,
      newSession: host.newSession,
      ask: ({ target, text, ink }, sketch) =>
        this.book.askAgent({
          leaf: this.front.leaf,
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
      doing: (session) => this.targets.find((one) => one.session === session)?.doing,
      picture: (id) => this.book.picture(id),
      append: async (answer) => {
        const added = await this.incoming.answer(answer);
        this.pen?.refresh();
        return added;
      },
      replaces: (sketch) =>
        this.editor.writable && this.editor.inks[sketch]
          ? (drawn) => {
              this.editor.inserts.illustrate(sketch, drawn);
              this.pen?.refresh();
            }
          : undefined,
      again: (id) => this.book.askAgentAgain(id),
      done: (id) => this.book.forgetAnswer(id),
      open: host.openChat && ((session, name) => void this.outgoing.showChat(session, name)),
      tell: (words) => this.said.tell(words),
      changed: () => this.pen?.update(),
    });
    this.toolbox = new Toolbox({
      agents: this.agents.trigger,
      changed: () => {
        this.editor.hand.mode = this.toolbox.doing;
        this.editor.hand.shapeKind = this.toolbox.shape;
        this.editor.hand.nib = this.toolbox.pen;
        this.editor.hand.eraserRadius = this.toolbox.eraserRadius;
        this.pen?.update();
      },
      toggled: () => {
        this.layout.sync();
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
      renamed: (name) => this.book.rename(this.front.leaf, name),
      named: () => this.editor.focusStart(),
      setCategory: (category) => this.book.change(this.front.leaf, { category }),
    });

    this.popovers = [
      this.sidebar.filterPopover,
      this.sidebar.categoryPopover,
      this.sharePopover.root,
      this.agents.root,
      this.chrome.morePopover,
      this.chrome.infoPopover,
      this.head.categoryPopover,
      this.toolbox.choices,
      this.toolbox.shapes,
      this.toolbox.papers,
    ];
    this.layout = new Layout({
      ink: host.ink,
      shell: this.shell,
      sidebar: this.sidebar.root,
      paper: this.paper,
      scroll: this.scroll,
      sheet: this.sheetInner,
      week: this.week.root,
      head: this.head,
      chrome: this.chrome,
      toolbox: this.toolbox,
      editor: this.editor,
      reshaped: () => {
        if (!this.layout.narrow) this.front.widened();
      },
      listed: () => this.front.drawSidebar(),
      changed: () => this.overlayChanged(),
    });
    this.front = new Front({
      book: this.book,
      editor: this.editor,
      said: this.said,
      head: this.head,
      margin: this.margin,
      sidebar: this.sidebar,
      chrome: this.chrome,
      week: this.week,
      toolbox: this.toolbox,
      layout: this.layout,
      paper: this.paper,
      scroll: this.scroll,
      shown: () => !this.shell.inert,
      turned: () => {
        this.agents.root.hidePopover();
        this.answers.show(this.front.leaf);
        this.pen?.refresh();
        this.bubble.hide();
        this.slash.hide();
      },
      changed: () => this.pen?.update(),
    });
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
    this.layout.sync();
    this.front.begin();
  }

  take(message: ToView): void {
    this.book.take(message);
  }

  afterSaves(done: () => void): void {
    this.book.afterSaves(done);
  }

  show(): void {
    this.outgoing.stay();
    this.pen?.resume();
    this.shell.inert = false;
    document.documentElement.dataset.shown = "";
    this.overlayChanged();
    this.front.show();
  }

  reopen(): void {
    this.front.reopen();
  }

  cancelPen(): void {
    this.editor.hand.penCancel();
  }

  hide(): void {
    this.cancelPen();
    this.layout.backToPen();
    this.noteMenu.hide();
    this.openPicker?.hidePopover();
    this.editor.finish();
    leave(document.body);
    this.front.sweep();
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
    // A touch beside an open picker only closes it. It draws nothing.
    this.scroll.inert = !!picker && (this.layout.penPaper || this.layout.drawMode);
    const covered =
      !this.shell.inert &&
      !!(picker || this.noteMenu.open || this.paper.inert || document.querySelector(".lightbox"));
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
    else if (this.noteMenu.open) this.noteMenu.hide();
    else if (picture) picture.click();
    else if (this.paper.inert) this.layout.setSidebarCollapsed(true);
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

    this.shell.append(this.sidebar.root, this.layout.dismissSidebar, this.paper);
    this.shell.inert = true;

    for (const popover of this.popovers)
      popover.addEventListener("toggle", () => this.overlayChanged());
    document.body.append(this.shell, ...this.incoming.fields, ...this.popovers, this.noteMenu.root);

    this.scroll.addEventListener("scroll", () => this.noteMenu.hide(), { passive: true });
    this.scroll.addEventListener(
      "pointerdown",
      (event) => {
        if (event.button === 2) this.noteMenu.pressed();
      },
      true,
    );
    this.scroll.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      if (this.editor.input === "handwriting" && event.pointerType === "touch") return;
      this.bubble.hide();
      this.noteMenu.onPage(event.clientX, event.clientY);
    });
    document.addEventListener("paste", (event) => this.onPaste(event));
    document.addEventListener("visibilitychange", () => this.front.checkDay());
    addEventListener("focus", () => this.front.checkDay());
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

    listenForTaps((fingers) => {
      if (
        this.layout.penFirst ||
        this.paper.inert ||
        this.scroll.inert ||
        this.toolbox.root.hidden ||
        !this.editor.writable
      )
        return;
      if (fingers === 2) this.editor.undo();
      else if (fingers === 3) this.editor.redo();
    });

    new ResizeObserver(() => this.front.dress()).observe(this.editor.root);
    new ResizeObserver(() => {
      this.front.placeWeekArrows();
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
    n: () => this.front.create(),
    f: () => {
      this.front.showList("notes");
      if (this.layout.sidebarCollapsed) this.layout.setSidebarCollapsed(false);
      this.sidebar.focusSearch();
    },
    F: () => this.toggleFormatBar(),
    "\\": () => this.toggleSidebar(),
    D: () => this.front.goToToday(),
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
    const { layout } = this;
    if (this.openPicker || document.querySelector(".lightbox")) return false;
    if (layout.overlaySidebar && !layout.sidebarCollapsed) layout.setSidebarCollapsed(true);
    else if (this.editor.hand.unchoose()) return true;
    else if (layout.drawMode) layout.setDrawMode(false);
    else if (layout.formatOpen) layout.setFormatOpen(false);
    else if (this.host.close) this.host.close();
    else return false;
    return true;
  }

  onResize(): void {
    this.layout.resize();
  }

  private toggleSidebar(): void {
    this.layout.setSidebarCollapsed(!this.layout.sidebarCollapsed);
  }

  private toggleFormatBar(): void {
    this.layout.setFormatOpen(!this.layout.formatOpen);
  }

  private runBlockAction(action: InsertAction, stripSlash: boolean): void {
    if (action === "file" || action === "ink") {
      if (stripSlash) this.editor.inserts.block(action, true);
      if (action === "file") this.incoming.pickFiles();
      else this.layout.setDrawMode(true);
      return;
    }
    if (this.editor.input === "handwriting") this.layout.setFormatOpen(true);
    this.editor.inserts.block(action, stripSlash);
    this.chrome.setActiveKind(this.editor.activeKind());
  }

  private updateSelectionUI(): void {
    const { caret } = this.editor;
    this.chrome.setActiveKind(this.editor.activeKind());
    const chosen = caret.selectedText().trim() !== "";
    this.bubble.position(chosen ? caret.selectionRect() : undefined, this.paper);
  }

  /** What the key at a line copies: its words, or on a page of prompts the whole prompt. */
  private thing(line: number): string {
    if (this.editor.tasks) return this.editor.wordsOf(line);
    return blocks(this.editor.lines).findLast((block) => block.name <= line)?.text ?? "";
  }
}
