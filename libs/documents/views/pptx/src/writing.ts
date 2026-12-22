import type { LiveText } from "@documents/text";
import type { EditorState } from "prosemirror-state";
import { EditorView } from "prosemirror-view";
import { pixels, type Shape, TURN_UNITS } from "./deck";
import { TEXT_INSET } from "./layout";
import { colorIn, levelRules, type Theme } from "./text";

/** The open text of a shape, over its place on the slide. */
export class Writing {
  readonly slide: string;
  readonly shape: string;
  readonly text: LiveText;
  private readonly holder = document.createElement("div");
  private readonly rules = document.createElement("style");
  private readonly view: EditorView;

  constructor(
    over: HTMLElement,
    slide: string,
    shape: string,
    text: LiveText,
    does: { canEdit(): boolean; typed(): void; left(): void },
  ) {
    this.slide = slide;
    this.shape = shape;
    this.text = text;
    this.holder.className = "slides-text";
    this.holder.append(this.rules);
    over.append(this.holder);
    this.view = new EditorView(this.holder, {
      state: text.state,
      editable: does.canEdit,
      dispatchTransaction: (transaction) => {
        this.show(text.apply(transaction));
        if (transaction.docChanged) does.typed();
      },
      handleDOMEvents: {
        blur: () => {
          does.left();
          return false;
        },
      },
    });
  }

  focus(): void {
    this.view.focus();
  }

  show(state: EditorState): void {
    this.view.updateState(state);
  }

  /** Puts the words where the slide would draw them; the slide begins at this corner. */
  place(shape: Shape, theme: Theme | null, corner: { left: number; top: number }, scale: number) {
    const { style } = this.holder;
    style.left = `${corner.left + pixels(shape.x) * scale}px`;
    style.top = `${corner.top + pixels(shape.y) * scale}px`;
    style.width = `${pixels(shape.width)}px`;
    style.minHeight = `${pixels(shape.height)}px`;
    style.padding = `${TEXT_INSET}px`;
    style.transform = `scale(${scale}) rotate(${shape.rotation / TURN_UNITS}deg)`;
    style.color = colorIn(theme, "scheme:tx1") ?? "#1a1a1a";
    this.rules.textContent = levelRules(shape.look, theme);
  }

  close(): void {
    this.holder.remove();
    this.view.destroy();
  }
}
