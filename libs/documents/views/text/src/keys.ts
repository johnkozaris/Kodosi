import { baseKeymap, chainCommands, createParagraphNear, splitBlockAs } from "prosemirror-commands";
import { history, redo, undo } from "prosemirror-history";
import { keymap } from "prosemirror-keymap";
import type { Command, Plugin } from "prosemirror-state";

const split = splitBlockAs(({ type, attrs }) => ({ type, attrs }));

// A new paragraph goes on with the look of the one that it leaves.
const newParagraph: Command = chainCommands(createParagraphNear, (state, dispatch) => {
  const marks = state.storedMarks ?? state.selection.$from.marks();
  return split(state, dispatch && ((transaction) => dispatch(transaction.ensureMarks(marks))));
});

const lineBreak: Command = (state, dispatch) => {
  const type = state.schema.nodes.hardBreak;
  if (!type) return false;
  dispatch?.(state.tr.replaceSelectionWith(type.create()).scrollIntoView());
  return true;
};

/** The keys that every text has, after the ones of its own. */
export function textKeys(own: Readonly<Record<string, Command>> = {}): Plugin[] {
  return [
    keymap(own),
    keymap({
      Enter: newParagraph,
      "Shift-Enter": lineBreak,
      "Mod-z": undo,
      "Mod-y": redo,
      "Shift-Mod-z": redo,
    }),
    keymap(baseKeymap),
    history(),
  ];
}
