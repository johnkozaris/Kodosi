import type { Ink } from "@notes/contract";
import { inkSheet, PAGE, redraw } from "../ink/ink";
import type { Pad, Step } from "../ink/pad";
import type { Editor, Moment } from "./editor";
import { drawingId, unchanged } from "./page";

/** A page of the notebook, as the pen has it. */
export class PagePad implements Pad {
  private readonly editor: Editor;

  constructor(editor: Editor) {
    this.editor = editor;
  }

  get layer(): HTMLElement {
    return this.editor.writing.layer;
  }

  get takesInk(): boolean {
    return this.editor.writable && this.editor.input !== "keyboard";
  }

  get writesOnly(): boolean {
    return this.editor.input === "handwriting";
  }

  surface(target: Element): HTMLElement | undefined {
    if (!this.takesInk || !this.editor.scroller?.contains(target)) return;
    if (target.closest("button, .head, .bubble, .file-img-bar")) return;
    const drawing = target.closest<HTMLElement>(".ln[data-ink]");
    // A table and a code block are for the keyboard.
    if (!drawing) return target.closest(".lines > :not(.text, .space)") ? undefined : this.layer;
    this.editor.blocks.fill(drawing);
    return drawing;
  }

  element(id: string): HTMLElement | undefined {
    if (id === PAGE) return this.layer;
    const { blocks, lines } = this.editor;
    const element = this.editor.lineAt(lines.findIndex((line) => drawingId(line) === id));
    if (element) blocks.fill(element);
    return element;
  }

  ink(id: string): Ink | undefined {
    return id === PAGE ? this.editor.writing.ink : this.editor.inks[id];
  }

  pin(strokes: ReadonlySet<number> | undefined): void {
    this.editor.writing.pinned = strokes;
  }

  /** It is one step for undo. */
  begin(): Step {
    const before = this.editor.now();
    this.editor.hold();
    return {
      put: (id, ink) => this.put(id, ink, before),
      over: () => this.editor.free(),
    };
  }

  private put(id: string, drawn: Ink, before: Moment): void {
    const { editor } = this;
    const overlay = id === PAGE || id.startsWith("file:");
    if (overlay || drawn.strokes.length || drawn.sketch) {
      const ink = id === PAGE ? editor.writing.commit(drawn) : drawn;
      const inks = { ...editor.inks, [id]: ink };
      if (overlay && !ink.strokes.length && !ink.paper) delete inks[id];
      editor.page = { ...editor.page, inks };
      if (id !== PAGE) {
        const element = this.element(id);
        const svg = element && inkSheet(element);
        if (svg) redraw(svg, ink);
        if (!overlay && ink.height !== before.page.inks[id]?.height) editor.layoutWriting();
      }
      editor.lasso.mark();
    } else this.remove(id);
    if (unchanged(before.page, editor.page, id)) return;
    editor.typing.pause();
    editor.remember(before);
    editor.changed();
  }

  /** A drawing with nothing on it goes away, and the caret stays in its line. */
  private remove(id: string): void {
    const { editor } = this;
    const line = editor.lines.findIndex((other) => drawingId(other) === id);
    if (line < 0) return;
    const caret = editor.caret.typing();
    editor.replaceLines(editor.lines.toSpliced(line, 1));
    editor.render();
    if (!caret) return;
    editor.caret.put({ ...caret, line: caret.line - (caret.line > line ? 1 : 0) }, false);
  }
}
