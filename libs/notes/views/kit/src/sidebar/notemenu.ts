import type { Target } from "@notes/contract";
import { say } from "@notes/words";
import type { Book } from "../book/book";
import type { Outgoing } from "../outgoing";
import type { Editor } from "../page/editor";
import { BLOCKS, type InlineFormat, type InsertAction } from "../page/formats";
import type { SharePayload } from "../share";
import { type ContextAction, ContextMenu } from "./contextmenu";

interface Parts {
  readonly book: Book;
  readonly editor: Editor;
  readonly outgoing: Outgoing;
  /** Who can get the words, unless this app opens no chats. */
  targets(): readonly Target[] | undefined;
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
    const { editor, outgoing, insert } = this.parts;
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
    this.offer(
      { x, y },
      chosen ? say("Send selection to agent") : say("Send note to agent"),
      () => payload,
      chosen
        ? [
            copy(say("Copy")),
            inline(say("Bold"), "bold"),
            inline(say("Italic"), "italic"),
            inline(say("Inline code"), "code"),
          ]
        : [
            copy(say("Copy as Markdown")),
            ...(["open", "table", "code", "ink", "file"] as const).map(block),
          ],
    );
  }

  onNote(leaf: string, place: Place): void {
    const { book, outgoing, remove } = this.parts;
    const read = () => outgoing.read(leaf);
    const page = book.page(leaf);
    // Asks for the note already, so that it is here once the person chose.
    book.has(leaf);
    const actions: ContextAction[] = [
      {
        icon: "copy",
        label: say("Copy as Markdown"),
        run: async () => {
          const note = await read();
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
    this.offer(place, say("Send note to agent"), read, actions);
  }

  private offer(
    place: Place,
    heading: string,
    read: () => SharePayload | Promise<SharePayload | undefined>,
    actions: readonly ContextAction[],
  ): void {
    const { outgoing, targets } = this.parts;
    this.show({
      ...place,
      heading,
      targets: targets(),
      onSend: async (target, immediate) => {
        const payload = await read();
        if (payload) await outgoing.send(target, payload, immediate);
      },
      actions,
    });
  }
}
