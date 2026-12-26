import { say } from "@notes/words";
import type { Head } from "./bars/head";
import type { Rail } from "./bars/rail";
import type { EditorChrome } from "./bars/toolbar";
import { button, leave } from "./dom";
import type { InkHost } from "./ink/handover";
import type { Editor } from "./page/editor";

interface Parts {
  readonly ink: InkHost | undefined;
  readonly shell: HTMLElement;
  readonly sidebar: HTMLElement;
  readonly paper: HTMLElement;
  /** What scrolls. The name of the page stands on it, or in the bar at the top. */
  readonly sheet: HTMLElement;
  readonly head: Head;
  readonly chrome: EditorChrome;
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
}

/** How the notebook lies in its window: the list, the bars and the pens, and whether keys or a pen write. */
export class Layout {
  readonly dismissSidebar = button("dismiss-sidebar");
  narrow: boolean;
  sidebarCollapsed: boolean;
  formatOpen = false;
  /** Whether a finger or the mouse draws. */
  drawMode = false;
  /** The person put the pens away, so not even a pen writes. */
  private pensAway = false;
  /** The choice of the person for a wide window. */
  private collapses = false;
  private stylusSeen: boolean;
  private readonly touch = matchMedia("(pointer: coarse)");
  private readonly parts: Parts;

  constructor(parts: Parts) {
    this.parts = parts;
    this.narrow = this.measured();
    this.sidebarCollapsed = this.overlaySidebar;
    this.stylusSeen = !!parts.ink;
    this.dismissSidebar.setAttribute("aria-label", say("Close"));
    this.dismissSidebar.addEventListener("click", () => this.setSidebarCollapsed(true));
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

  /** The list lies over the paper when it opens. */
  get overlaySidebar(): boolean {
    return this.narrow || this.penPaper;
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
    const em = Number.parseFloat(getComputedStyle(document.documentElement).fontSize);
    return window.innerWidth < Math.max(680, (this.penPaper ? 33 : 37) * em);
  }

  resize(): void {
    const { shell } = this.parts;
    const narrow = this.measured();
    if (narrow !== this.narrow) {
      this.narrow = narrow;
      this.sidebarCollapsed = this.overlaySidebar || this.collapses;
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
    const { shell, sidebar, paper, sheet, head, chrome, rail, editor } = this.parts;
    const { narrow, drawMode, formatOpen, penFirst, pensOut } = this;
    const { dataset } = shell;
    const tablet = !narrow && this.penPaper;
    shell.toggleAttribute("data-pen-tablet", tablet);
    if (tablet && head.root.parentElement === sheet) chrome.inlineHeading(head.root);
    else if (!tablet && head.root.parentElement !== sheet) sheet.prepend(head.root);
    dataset.narrow = String(narrow);
    dataset.sidebar = this.sidebarCollapsed ? "closed" : "open";
    if (!this.sidebarCollapsed && sidebar.inert) this.parts.listed();
    sidebar.inert = this.sidebarCollapsed;
    this.dismissSidebar.hidden = !tablet || this.sidebarCollapsed;
    paper.inert = this.overlaySidebar && !this.sidebarCollapsed;
    chrome.setSidebarCollapsed(this.sidebarCollapsed);
    chrome.useKeyboard(penFirst);
    chrome.setFormatOpen(formatOpen);
    chrome.setPensOut(pensOut);

    const { input } = this;
    if (editor.input !== input) {
      head.editable = input !== "handwriting";
      shell.toggleAttribute("data-handwriting", input === "handwriting");
      editor.input = input;
    }
    editor.pens = pensOut || penFirst;
    editor.hand.drawWithPointer = drawMode;
    document.documentElement.toggleAttribute("data-draw", drawMode);

    const moved = rail.root.hidden === pensOut || dataset.side !== rail.side;
    dataset.side = rail.side;
    rail.root.hidden = !pensOut;
    if (!pensOut) rail.close();
    if (moved) this.parts.penned();
    this.parts.changed();
  }

  private get input(): Editor["input"] {
    if (this.pensAway || (this.penFirst && this.formatOpen)) return "keyboard";
    return this.penFirst ? "handwriting" : "mixed";
  }

  setSidebarCollapsed(collapsed: boolean): void {
    this.sidebarCollapsed = collapsed;
    if (!this.overlaySidebar) this.collapses = collapsed;
    this.sync();
  }

  /** Under a finger the keyboard and the pens take turns. */
  private get takeTurns(): boolean {
    return this.penFirst || this.touch.matches;
  }

  setFormatOpen(open: boolean): void {
    const { chrome, editor } = this.parts;
    if (open && this.takeTurns) this.drawMode = false;
    this.formatOpen = open;
    this.sync();
    if (!open) return;
    if (this.penFirst) editor.writeBelow();
    chrome.setActiveKind(editor.activeKind());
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
    if (on && this.takeTurns) {
      this.formatOpen = false;
      leave(this.parts.editor.root);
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
