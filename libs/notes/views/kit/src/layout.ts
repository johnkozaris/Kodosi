import { say } from "@notes/words";
import type { Head } from "./bars/head";
import type { EditorChrome } from "./bars/toolbar";
import type { Toolbox } from "./bars/toolbox";
import { button } from "./dom";
import type { InkHost } from "./ink/handover";
import type { Editor } from "./page/editor";

interface Parts {
  readonly ink: InkHost | undefined;
  readonly shell: HTMLElement;
  readonly sidebar: HTMLElement;
  readonly paper: HTMLElement;
  /** The page with what floats over it. */
  readonly stage: HTMLElement;
  /** What scrolls. The name of the page stands on it, or in the bar at the top. */
  readonly sheet: HTMLElement;
  readonly week: HTMLElement;
  readonly head: Head;
  readonly chrome: EditorChrome;
  readonly toolbox: Toolbox;
  readonly editor: Editor;
  /** The window became narrow, or wide again. */
  reshaped(): void;
  /** The list comes into view. */
  listed(): void;
  /** Something else lies over the paper now, or something else writes on it. */
  changed(): void;
}

/** How the notebook lies in its window: the list, the bars and the tools, and whether keys or a pen write. */
export class Layout {
  readonly dismissSidebar = button("dismiss-sidebar");
  narrow: boolean;
  sidebarCollapsed: boolean;
  formatOpen = false;
  drawMode = false;
  /** The choice of the person for a wide window. */
  private collapses = false;
  private toolsBelow = false;
  private stylusSeen: boolean;
  private readonly touch = matchMedia("(pointer: coarse)");
  private readonly parts: Parts;

  constructor(parts: Parts) {
    this.parts = parts;
    this.narrow = this.measured();
    this.sidebarCollapsed = this.overlaySidebar;
    this.stylusSeen = !!parts.ink;
    if (parts.ink) parts.toolbox.show();
    if (parts.ink || this.touch.matches) parts.chrome.useFingerTool();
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

  /** Whether the tools stand at the bottom, where a person can choose that. */
  get toolsAtBottom(): boolean | undefined {
    return this.penPaper && !this.narrow && !this.formatOpen ? this.toolsBelow : undefined;
  }

  moveTools(): void {
    this.toolsBelow = !this.toolsBelow;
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
    this.syncInput();
    const { shell, sidebar, paper, stage, sheet, week, head, chrome, toolbox, editor } = this.parts;
    const { narrow } = this;
    const tablet = !narrow && this.penPaper;
    const tucked =
      toolbox.collapsed &&
      !toolbox.root.hidden &&
      (tablet || this.drawMode || editor.input === "handwriting");
    shell.toggleAttribute("data-pen-tablet", tablet);
    shell.toggleAttribute("data-tucked", tucked);
    if (tablet && head.root.parentElement === sheet) chrome.inlineHeading(head.root);
    else if (!tablet && head.root.parentElement !== sheet) sheet.prepend(head.root);
    if (!tucked && (tablet || narrow || this.touch.matches)) chrome.inlineToggle(toolbox.toggle);
    else if (toolbox.toggle.parentElement !== toolbox.root) toolbox.root.append(toolbox.toggle);
    const bottom = tablet && this.toolsBelow;
    const anchor = bottom ? week : stage;
    if (toolbox.root.nextElementSibling !== anchor) anchor.before(toolbox.root);
    toolbox.root.toggleAttribute("data-bottom", bottom);
    shell.dataset.narrow = String(narrow);
    shell.dataset.sidebar = this.sidebarCollapsed ? "closed" : "open";
    if (!this.sidebarCollapsed && sidebar.inert) this.parts.listed();
    sidebar.inert = this.sidebarCollapsed;
    this.dismissSidebar.hidden = !tablet || this.sidebarCollapsed;
    paper.inert = this.overlaySidebar && !this.sidebarCollapsed;
    chrome.setSidebarCollapsed(this.sidebarCollapsed);
    this.parts.changed();
  }

  setSidebarCollapsed(collapsed: boolean): void {
    this.sidebarCollapsed = collapsed;
    if (!this.overlaySidebar) this.collapses = collapsed;
    this.sync();
  }

  setFormatOpen(open: boolean): void {
    const { chrome, toolbox, editor } = this.parts;
    if (open && this.drawMode && (this.penFirst || this.touch.matches)) this.setDrawMode(false);
    this.formatOpen = open;
    chrome.setFormatOpen(open);
    this.syncInput();
    if (!this.penFirst && this.touch.matches) {
      if (open) toolbox.hide();
      else if (this.stylusSeen) toolbox.show();
    }
    if (open && this.penFirst) editor.focusEnd();
    if (open) chrome.setActiveKind(editor.activeKind());
    this.sync();
  }

  /** Where the pen writes first, the keyboard stays for one page only. */
  backToPen(): void {
    if (this.penFirst && this.formatOpen) this.setFormatOpen(false);
  }

  setDrawMode(on: boolean): void {
    const { chrome, toolbox, editor } = this.parts;
    if (on && this.formatOpen && (this.penFirst || this.touch.matches)) this.setFormatOpen(false);
    this.drawMode = on;
    editor.hand.drawWithPointer = on;
    chrome.setDrawMode(on);
    document.documentElement.toggleAttribute("data-draw", on);
    if (on) {
      const active = document.activeElement;
      if (this.touch.matches && active instanceof HTMLElement && active.isContentEditable)
        active.blur();
      toolbox.expand();
    } else if (!this.stylusSeen) {
      toolbox.hide();
    }
    this.sync();
  }

  private syncInput(): void {
    const { shell, head, chrome, toolbox, editor } = this.parts;
    const input = this.penFirst ? (this.formatOpen ? "keyboard" : "handwriting") : "mixed";
    if (input === editor.input) return;
    shell.toggleAttribute("data-handwriting", input === "handwriting");
    chrome.useKeyboard(this.penFirst);
    head.editable = input !== "handwriting";
    editor.input = input;
    if (input === "keyboard") toolbox.hide();
    else toolbox.show();
    this.parts.changed();
  }

  /** The first pen that comes near brings the tools, and a finger takes the look for a pen away. */
  private pointed({ pointerType }: PointerEvent): void {
    const { dataset } = document.documentElement;
    if (pointerType === "pen") {
      dataset.pen = "";
      this.stylusSeen = true;
      if (this.parts.editor.input !== "keyboard" && !(this.touch.matches && this.formatOpen))
        this.parts.toolbox.show();
    } else if (pointerType === "touch" && !this.drawMode) {
      delete dataset.pen;
    }
  }
}
