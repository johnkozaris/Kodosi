import { collab, receiveTransaction, sendableSteps } from "prosemirror-collab";
import { baseKeymap, chainCommands, createParagraphNear, splitBlockAs } from "prosemirror-commands";
import { history, redo, undo } from "prosemirror-history";
import { keymap } from "prosemirror-keymap";
import type { Command, EditorState, Plugin, Transaction } from "prosemirror-state";
import { Step } from "prosemirror-transform";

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

/** What a text needs that people write together, with its own keys before the ones of every text. */
export function textPlugins(
  client: string,
  keys: Readonly<Record<string, Command>> = {},
): Plugin[] {
  return [
    keymap(keys),
    keymap({
      Enter: newParagraph,
      "Shift-Enter": lineBreak,
      "Mod-z": undo,
      "Mod-y": redo,
      "Shift-Mod-z": redo,
    }),
    keymap(baseKeymap),
    history(),
    collab({ clientID: client }),
  ];
}

/** The steps that the host still has to take, or nothing. */
export function unsentSteps(state: EditorState): unknown[] | null {
  return sendableSteps(state)?.steps.map((step) => step.toJSON()) ?? null;
}

export function received(state: EditorState, steps: readonly Step[], client: string): Transaction {
  const clients = steps.map(() => client);
  return receiveTransaction(state, steps, clients, { mapSelectionBackward: true });
}

export function stepsIn(state: EditorState, steps: readonly unknown[]): Step[] {
  return steps.map((step) => Step.fromJSON(state.schema, step));
}
