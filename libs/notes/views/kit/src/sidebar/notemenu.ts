import { say } from "@notes/words";
import type { Book } from "../book/book";
import type { Outgoing } from "../outgoing";
import type { Editor } from "../page/editor";
import { BLOCKS, type InlineFormat, type InsertAction } from "../page/formats";
import { type ContextAction, ContextMenu } from "./contextmenu";

interface Parts {
  readonly book: Book;
  readonly editor: Editor;
  readonly outgoing: Outgoing;
  /** Asks an agent about these words, or about the page in front. */
  ask(words?: string): void;
  /** Turns to a page. */
  show(leaf: string): void;
  insert(action: InsertAction): void;
  remove(leaf: string): void;
  changed(): void;
}

interface Place {
  readonly x: number;
  readonly y: number;
  readonly source?: HTMLElement | undefined;
}

/** The menu at the pointer, for the page or for a note in the list. */
export class NoteMenu extends ContextMenu {
  private readonly parts: Parts;
  /** The press that opens the menu can take the selection away. */
  private selected = "";

  constructor(parts: Parts) {
    super(() => parts.changed());
    this.parts = parts;
  }

  pressed(): void {
    this.selected = this.parts.outgoing.selection;
  }

  onPage(x: number, y: number): void {
    const { ask, editor, outgoing, insert } = this.parts;
    const chosen = outgoing.selection || this.selected;
    this.selected = "";
    const payload = chosen ? outgoing.selected(chosen) : outgoing.note();
    const copy = (label: string): ContextAction => ({
      icon: "copy",
      label,
      run: () => void outgoing.copy(payload.text),
    });
    const inline = (label: string, format: InlineFormat): ContextAction => ({
      icon: format === "code" ? "code" : "format",
      label,
      run: () => editor.inserts.format(format),
    });
    const block = (action: InsertAction): ContextAction => ({
      icon: BLOCKS[action].icon,
      label: BLOCKS[action].title(),
      run: () => insert(action),
    });
    const actions = chosen
      ? [
          { icon: "brand", label: say("Ask about this part"), run: () => ask(chosen) } as const,
          copy(say("Copy")),
          inline(say("Bold"), "bold"),
          inline(say("Italic"), "italic"),
          inline(say("Inline code"), "code"),
        ]
      : [
          { icon: "brand", label: say("Ask about this page"), run: () => ask() } as const,
          copy(say("Copy as Markdown")),
          ...(["open", "table", "code", "ink", "file"] as const).map(block),
        ];
    this.show({ x, y, actions });
  }

  onNote(leaf: string, place: Place): void {
    const { ask, book, outgoing, remove, show } = this.parts;
    const page = book.page(leaf);
    // Asks for the note already, so that it is here once the person chose.
    book.has(leaf);
    const actions: ContextAction[] = [
      {
        icon: "brand",
        label: say("Ask about this note"),
        run: () => {
          show(leaf);
          ask();
        },
      },
      {
        icon: "copy",
        label: say("Copy as Markdown"),
        run: async () => {
          const note = await outgoing.read(leaf);
          if (note) await outgoing.copy(note.text);
        },
      },
    ];
    if (page)
      actions.push(
        {
          icon: "pin",
          label: page.pinned ? say("Unpin note") : say("Pin note"),
          run: () => book.pin(leaf),
        },
        {
          icon: "trash",
          label: say("Remove note"),
          danger: true,
          run: () => remove(leaf),
        },
      );
    this.show({ ...place, actions });
  }
}
