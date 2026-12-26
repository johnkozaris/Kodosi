import { say } from "@notes/words";
import type { FormatBar } from "./bars/formatbar";
import type { Head } from "./bars/head";
import type { Rail } from "./bars/rail";
import type { TopBar } from "./bars/topbar";
import { button, leave } from "./dom";
import type { InkHost } from "./ink/handover";
import type { Editor } from "./page/editor";

interface Parts {
  readonly ink: InkHost | undefined;
  readonly shell: HTMLElement;
  readonly sidebar: HTMLElement;
  readonly paper: HTMLElement;
  /** What scrolls. The head of the page stands on it, or in the bar at the top. */
  readonly sheet: HTMLElement;
  readonly head: Head;
  readonly topbar: TopBar;
  readonly formatBar: FormatBar;
  readonly rail: Rail;
  readonly editor: Editor;
  /** The window became narrow, or wide again. */
  reshaped(): void;
  /** The list comes into view. */
  listed(): void;
  /** Something else lies over the paper now, or something else writes on it. */
  changed(): void;
  /** The pens came out, went away or went to the other side. */
  penned(): void;
  /** Only the page shows now, or its tools are back. */
  focused(on: boolean): void;
}

/** How the notebook lies in its window: the list, the bars and the pens, and whether keys or a pen write. */
export class Layout {
  readonly dismissList = button("dismiss-list");
  narrow: boolean;
  formatOpen = false;
  /** Whether a finger or the mouse draws. */
  drawMode = false;
  /** Only the page shows, without its tools. */
  focused = false;
  /** The person put the pens away, so not even a pen writes. */
  private pensAway = false;
  /** Whether the person wants the list beside the page, where it has room there. */
  private beside = true;
  /** Whether it lies over the page now, where it has none. */
  private over = false;
  private stylusSeen: boolean;
  private readonly touch = matchMedia("(pointer: coarse)");
  private readonly parts: Parts;

  constructor(parts: Parts) {
    this.parts = parts;
    this.narrow = this.measured();
    this.stylusSeen = !!parts.ink;
    this.dismissList.setAttribute("aria-label", say("Close"));
    this.dismissList.addEventListener("click", () => this.openList(false));
    for (const sign of ["pointerover", "pointerdown"] as const)
      document.addEventListener(sign, (event) => this.pointed(event), true);
  }

  /** A screen of e-paper with a pen. */
  get penPaper(): boolean {
    return !!this.parts.ink && document.documentElement.dataset.paper === "on";
  }

  /** The pen writes until the person asks for the keyboard. */
  get penFirst(): boolean {
    return this.penPaper || this.parts.ink?.penFirst === true;
  }

  /** In a small window, and under a finger or a pen, the page has all the room. The list lies over it. */
  get overlay(): boolean {
    return this.narrow || this.touch.matches || this.penFirst;
  }

  get listOpen(): boolean {
    return !this.focused && (this.overlay ? this.over : this.beside);
  }

  /** Whether the pens lie ready. */
  get pensOut(): boolean {
    if (this.pensAway) return false;
    if (this.penFirst) return !this.formatOpen;
    return this.drawMode || (this.stylusSeen && !(this.touch.matches && this.formatOpen));
  }

  /** Whether a finger draws beside the pen, where there are both. */
  get finger(): boolean | undefined {
    const both = this.penFirst || (this.touch.matches && this.stylusSeen);
    return both ? this.drawMode : undefined;
  }

  drawWithFinger(on: boolean): void {
    this.drawMode = on;
    this.sync();
  }

  private measured(): boolean {
    // On its side a phone is wide, but so low that nothing has room beside the page.
    if (this.touch.matches && Math.min(screen.width, screen.height) < 600) return true;
    const em = Number.parseFloat(getComputedStyle(document.documentElement).fontSize);
    return window.innerWidth < Math.max(680, (this.penPaper ? 33 : 37) * em);
  }

  resize(): void {
    const { shell } = this.parts;
    const narrow = this.measured();
    if (narrow !== this.narrow) {
      this.narrow = narrow;
      this.over = false;
      shell.dataset.resizing = "true";
      requestAnimationFrame(() => {
        delete shell.dataset.resizing;
      });
      this.parts.reshaped();
    }
    this.sync();
  }

  /** Puts everything where it belongs now. */
  sync(): void {
    const { shell, sidebar, paper, sheet, head, topbar, formatBar, rail, editor } = this.parts;
    const { drawMode, focused, formatOpen, listOpen, narrow, overlay, penFirst, pensOut } = this;
    const { dataset } = shell;
    if (shell.hasAttribute("data-focus") !== focused) {
      shell.toggleAttribute("data-focus", focused);
      this.parts.focused(focused);
    }
    dataset.narrow = String(narrow);
    dataset.list = listOpen ? "open" : "closed";
    shell.toggleAttribute("data-overlay", overlay);
    if (overlay) topbar.take(head.root);
    else if (head.root.parentElement !== sheet) sheet.prepend(head.root);
    if (listOpen && sidebar.inert) this.parts.listed();
    sidebar.inert = !listOpen;
    this.dismissList.hidden = !overlay || !listOpen;
    paper.inert = overlay && listOpen;
    topbar.show({ overlay, listOpen, pensOut, formatOpen, penFirst, focused });
    formatBar.open = formatOpen && !focused;

    const { input } = this;
    if (editor.input !== input) {
      shell.toggleAttribute("data-handwriting", input === "handwriting");
      editor.input = input;
    }
    editor.pens = pensOut || penFirst;
    editor.hand.drawWithPointer = drawMode;
    document.documentElement.toggleAttribute("data-draw", drawMode);

    const railOut = pensOut && !focused;
    const turned = rail.root.hidden === railOut;
    const moved = turned || dataset.side !== rail.side;
    dataset.side = rail.side;
    if (turned) this.layPens(railOut);
    if (moved) this.parts.penned();
    this.parts.changed();
  }

  /** On a phone the pens take a row above the words. What the person scrolled to keeps its place. */
  private layPens(out: boolean): void {
    const { shell, rail, editor } = this.parts;
    const { root, scroller } = editor;
    const from = root.getBoundingClientRect().top;
    shell.toggleAttribute("data-pens", out);
    rail.root.hidden = !out;
    if (!out) rail.close();
    if (scroller?.scrollTop) scroller.scrollTop += root.getBoundingClientRect().top - from;
  }

  private get input(): Editor["input"] {
    if (this.pensAway || (this.penFirst && this.formatOpen)) return "keyboard";
    return this.penFirst ? "handwriting" : "mixed";
  }

  openList(open: boolean): void {
    if (open) this.focused = false;
    if (this.overlay) this.over = open;
    else this.beside = open;
    this.sync();
  }

  focus(on: boolean): void {
    this.focused = on;
    this.over = false;
    this.sync();
  }

  /** Under a finger the keyboard and the pens take turns. */
  private get takeTurns(): boolean {
    return this.penFirst || this.touch.matches;
  }

  setFormatOpen(open: boolean): void {
    const { formatBar, editor } = this.parts;
    if (open && this.takeTurns) this.drawMode = false;
    if (open) this.focused = false;
    this.formatOpen = open;
    this.sync();
    if (!open) return;
    if (this.penFirst) editor.writeBelow();
    formatBar.mark(editor.activeKind());
  }

  /** Where the pen writes first, the keyboard stays for one page only. */
  backToPen(): void {
    if (this.penFirst && this.formatOpen) this.setFormatOpen(false);
  }

  /** The notes close. The next time the pens lie ready again. */
  closed(): void {
    this.pensAway = false;
    this.backToPen();
    this.sync();
  }

  /** The one key for the pens. A pen draws by itself, and where there is none, a finger or the mouse does. */
  usePens(on: boolean): void {
    const pen = this.penFirst || this.stylusSeen;
    this.pensAway = pen && !on;
    this.drawMode = on && !this.penFirst && !(pen && this.touch.matches);
    if (on) this.focused = false;
    if (on && this.takeTurns) {
      this.formatOpen = false;
      leave(document.body);
    }
    this.sync();
  }

  /** The first pen that comes near brings the pens out, and a finger takes the look for one away. */
  private pointed({ pointerType }: PointerEvent): void {
    const { dataset } = document.documentElement;
    if (pointerType === "pen") {
      dataset.pen = "";
      if (this.stylusSeen) return;
      this.stylusSeen = true;
      this.sync();
    } else if (pointerType === "touch" && !this.drawMode) {
      delete dataset.pen;
    }
  }
}
