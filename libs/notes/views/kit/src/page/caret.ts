import type { Editor } from "./editor";
import { written } from "./inline";
import { ended, type Place, words } from "./lines";

export interface Selected {
  readonly from: Place;
  readonly to: Place;
  readonly collapsed: boolean;
}

export function isBlockElement(node: unknown): boolean {
  if (!(node instanceof HTMLElement)) return false;
  const k = node.dataset.kind;
  return k === "ink" || k === "file" || k === "hr" || k === "code" || k === "table-block";
}

/** Where the person is in the text of an editor, by line and letter. */
export class Caret {
  private readonly editor: Editor;

  constructor(editor: Editor) {
    this.editor = editor;
  }

  /** `lines` are what is written, when the page does not have it yet. */
  selected(lines = this.editor.lines): Selected | undefined {
    const selection = getSelection();
    const { anchorNode, focusNode } = selection ?? {};
    if (!selection || !anchorNode || !focusNode) return undefined;
    if (anchorNode === this.editor.root || !this.editor.root.contains(anchorNode)) return undefined;
    // Tables and code have a caret of their own.
    const holder = anchorNode instanceof Element ? anchorNode : anchorNode.parentElement;
    if (holder?.closest(".table-wrap, .code-block")) return undefined;
    const anchor = this.placeOf(anchorNode, selection.anchorOffset, lines);
    const focus = this.placeOf(focusNode, selection.focusOffset, lines);
    if (!anchor || !focus) return undefined;
    const forward =
      anchor.line < focus.line || (anchor.line === focus.line && anchor.at <= focus.at);
    return {
      from: forward ? anchor : focus,
      to: forward ? focus : anchor,
      collapsed: selection.isCollapsed,
    };
  }

  private placeOf(node: Node, offset: number, lines: Editor["lines"]): Place | undefined {
    const inside = (node instanceof Element ? node : node.parentElement)?.closest<HTMLElement>(
      ".ln",
    );
    if (!inside) {
      const child = node.childNodes[Math.min(offset, node.childNodes.length - 1)];
      const line = this.editor.lineOf(child);
      return line < 0 ? undefined : { line, at: 0 };
    }
    const line = this.editor.lineOf(inside);
    if (line < 0) return undefined;
    if (isBlockElement(inside)) return { line, at: 0 };
    const before = document.createRange();
    before.selectNodeContents(inside);
    try {
      before.setEnd(node, offset);
    } catch {
      return { line, at: 0 };
    }
    const at = before.toString().length;
    return { line, at: inside.dataset.preview ? written(lines[line]?.text ?? "", at) : at };
  }

  put(place: Place, reveal = true): void {
    if (!this.editor.canType) return;
    const element = this.editor.elements[place.line];
    if (!element) return;
    this.editor.setActiveLine(place.line);
    const selection = getSelection();
    if (isBlockElement(element)) {
      selection?.removeAllRanges();
      element.focus({ preventScroll: true });
    } else {
      const run = element.parentElement;
      if (run !== document.activeElement) run?.focus({ preventScroll: true });
      const text = element.firstChild instanceof Text ? element.firstChild : undefined;
      if (text) selection?.collapse(text, Math.min(place.at, text.length));
      else selection?.collapse(element, 0);
    }
    if (reveal) element.scrollIntoView({ block: "nearest" });
  }

  clampCaretIntoLine(): void {
    const selection = getSelection();
    if (!selection || !selection.isCollapsed || !selection.anchorNode) return;
    const node = selection.anchorNode;
    if (!(node instanceof HTMLElement) || !node.classList.contains("text")) return;
    if (!this.editor.root.contains(node)) return;
    const children = [...node.children].filter((c): c is HTMLElement => c instanceof HTMLElement);
    if (!children.length) return;
    const at = Math.min(selection.anchorOffset, children.length - 1);
    const target = children[at] ?? children[0];
    if (!target) return;
    const lineIndex = this.editor.elements.indexOf(target);
    if (lineIndex >= 0) this.put({ line: lineIndex, at: 0 }, false);
  }

  typing(): Place | undefined {
    const active = document.activeElement;
    const run = active?.parentElement === this.editor.root && active.classList.contains("text");
    return run ? this.selected()?.to : undefined;
  }

  current(): number | undefined {
    const active = document.activeElement;
    if (
      active instanceof HTMLElement &&
      isBlockElement(active) &&
      active.parentElement === this.editor.root
    )
      return this.editor.lineOf(active);
    return active && this.editor.root.contains(active) ? this.selected()?.to.line : undefined;
  }

  // A table is one element for all of its lines, and its cells and code have a caret of their own.
  lineInHand(): number | undefined {
    const block = document.activeElement?.closest<HTMLElement>(".table-wrap, .code-block");
    const line = block ? this.editor.elements.lastIndexOf(block) : -1;
    return line < 0 ? this.current() : line;
  }

  selectedText(): string {
    const sel = this.selected();
    if (sel && !sel.collapsed)
      return words(this.editor.lines, sel.from, ended(this.editor.lines, sel.from, sel.to));
    const native = getSelection();
    return native?.anchorNode && this.editor.root.contains(native.anchorNode)
      ? native.toString()
      : "";
  }

  selectionRect(): DOMRect | undefined {
    const sel = getSelection();
    if (!sel || sel.isCollapsed || !sel.rangeCount || !sel.anchorNode) return undefined;
    if (!this.editor.root.contains(sel.anchorNode)) return undefined;
    const rect = sel.getRangeAt(0).getBoundingClientRect();
    return rect.width > 0 || rect.height > 0 ? rect : undefined;
  }

  // The caret and not its line: a paragraph or a block of code can be taller than what a keyboard leaves.
  reveal(): void {
    const active = document.activeElement;
    if (!active || !this.editor.root.contains(active)) return;
    const selection = getSelection();
    const caret =
      selection?.rangeCount && active.contains(selection.focusNode)
        ? selection.getRangeAt(0).getClientRects()[0]
        : undefined;
    if (!caret || !this.editor.scroller) {
      (this.editor.elements[this.current() ?? -1] ?? active).scrollIntoView({ block: "nearest" });
      return;
    }
    const view = this.editor.scroller.getBoundingClientRect();
    // Bars float over the edges of the page.
    const { scrollPaddingTop, scrollPaddingBottom } = getComputedStyle(this.editor.scroller);
    const below =
      caret.bottom + caret.height - view.bottom + Number.parseFloat(scrollPaddingBottom);
    const above = caret.top - caret.height - view.top - Number.parseFloat(scrollPaddingTop);
    if (below > 0) this.editor.scroller.scrollTop += below;
    else if (above < 0) this.editor.scroller.scrollTop += above;
  }
}
