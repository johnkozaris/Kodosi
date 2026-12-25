import { Bar, Zoom } from "@documents/bar";
import { type Area, areaOf, type Client, element, type Pictures, settled } from "@documents/client";
import { historyKeys, type Opened, SharedText } from "@documents/text";
import { say } from "@documents/words";
import { Node as ProseNode } from "prosemirror-model";
import { Plugin } from "prosemirror-state";
import type { EditorView } from "prosemirror-view";
import { lostLines } from "./lost";
import { schema } from "./schema";
import { indented, indentOf, newLine, outdented, pastedSlice } from "./text";
import "./plain.css";

class PlainEditor extends SharedText<{ doc: unknown }> implements Pictures {
  protected readonly bar: Bar;
  protected readonly holder = element("div", "document-page plain-page");
  private areas: Area[] = [];

  constructor(root: HTMLElement, client: Client) {
    super(root, client);
    const zoom = new Zoom({
      area: this.holder,
      inset: 0,
      scale: (scale) => this.holder.style.setProperty("--zoom", String(scale)),
    });
    this.bar = new Bar(say("Text"), zoom, this.status);
    root.append(this.bar.element, this.holder);
  }

  protected open(snapshot: { doc: unknown }): Opened {
    const doc = ProseNode.fromJSON(schema, snapshot.doc);
    const indent = indentOf(doc);
    return {
      doc,
      keys: {
        Tab: indented(indent),
        "Shift-Tab": outdented(indent),
        Enter: newLine,
        "Shift-Enter": newLine,
      },
      plugins: [new Plugin({ view: (view) => this.numbersLines(view) }), lostLines(this.status)],
      attributes: {
        class: "plain-text",
        spellcheck: "false",
        autocapitalize: "off",
        autocorrect: "off",
        translate: "no",
      },
      clipboardTextSerializer: ({ content }) => content.textBetween(0, content.size, "\n"),
      clipboardTextParser: (text) => pastedSlice(text),
      handlePaste: (view, event) => {
        const text = event.clipboardData?.getData("text/plain");
        if (!text) return false;
        view.dispatch(view.state.tr.replaceSelection(pastedSlice(text)).scrollIntoView());
        return true;
      },
    };
  }

  protected showKeys(view: EditorView): void {
    const { keys, refresh } = historyKeys(view);
    this.bar.show(keys, refresh);
  }

  /** Keeps room for the widest number of a line. */
  private numbersLines(view: EditorView) {
    const update = ({ state }: EditorView) => {
      const digits = String(String(state.doc.childCount).length);
      if (this.holder.style.getPropertyValue("--digits") !== digits) {
        this.holder.style.setProperty("--digits", digits);
      }
    };
    update(view);
    return { update };
  }

  async pictures(): Promise<number> {
    await settled();
    if (!this.view) return 0;
    const page = areaOf(this.holder);
    const area = (top: number, bottom: number): Area => ({ ...page, y: top, height: bottom - top });
    this.areas = [];
    let top = page.y;
    let bottom = top;
    for (const line of this.view.dom.children) {
      const { y, height } = areaOf(line);
      if (y + height - top > window.innerHeight && bottom > top) {
        this.areas.push(area(top, bottom));
        top = bottom;
      }
      bottom = y + height;
    }
    this.areas.push(area(top, page.y + page.height));
    return this.areas.length;
  }

  async picture(index: number): Promise<Area> {
    const area = this.areas[index];
    if (!area) throw new Error(`There is no page ${index + 1}.`);
    return area;
  }
}

export function createEditor(element: HTMLElement, client: Client): PlainEditor {
  return new PlainEditor(element, client);
}
