import { type Client, type Editor, type Person, type Sent, Status } from "@documents/client";
import type { Changed, Peer } from "@documents/contract";
import { history, redo, undo } from "@tiptap/pm/history";
import { keymap } from "@tiptap/pm/keymap";
import type { Command, EditorState, Plugin, Transaction } from "@tiptap/pm/state";
import { Step } from "@tiptap/pm/transform";
import type { EditorView } from "@tiptap/pm/view";
import { collab, receiveTransaction, sendableSteps } from "prosemirror-collab";
import { peersPlugin, showPeers } from "./marks";
import { Waiting } from "./waiting";

/** The editor of a file that is one text. What someone types in it stays until the file has it. */
export abstract class SharedText<Snapshot> implements Editor {
  readonly status: Status;
  protected readonly client: Client;
  protected abstract readonly view: EditorView | undefined;
  private readonly key = crypto.randomUUID();
  private readonly waiting = new Waiting();
  private unloaded: EditorState | undefined;
  private placeWaits = false;

  constructor(root: HTMLElement, client: Client) {
    this.client = client;
    this.status = new Status(root);
  }

  /** Puts an editor with the snapshot in place of the one that is open. */
  protected abstract open(snapshot: Snapshot, person: Person): EditorView;

  abstract closed(): void;

  protected plugins(keys: Record<string, Command>): Plugin[] {
    return [
      collab({ clientID: this.key }),
      history(),
      keymap({ "Mod-z": undo, "Mod-y": redo, "Shift-Mod-z": redo, ...keys }),
      peersPlugin(),
    ];
  }

  load(snapshot: unknown, person: Person, sent: Sent): void {
    const before = this.view?.state ?? this.unloaded;
    this.unloaded = before;
    const view = this.open(snapshot as Snapshot, person);
    const carried = this.waiting.loaded(view.state.doc, before, sent);
    this.unloaded = undefined;
    if (carried.steps.length > 0) {
      const transaction = view.state.tr.setMeta("addToHistory", false);
      for (const step of carried.steps) transaction.maybeStep(step);
      view.dispatch(transaction);
    }
    if (carried.lost !== undefined) this.status.kept(carried.lost);
  }

  protected send(transaction: Transaction): void {
    if (transaction.docChanged) this.client.pull();
    if (transaction.selectionSet || transaction.docChanged) this.sendPlace();
  }

  private sendPlace(): void {
    const state = this.view?.state;
    if (!state) return;
    this.placeWaits = sendableSteps(state) !== null;
    if (!this.placeWaits) {
      this.client.place({ from: state.selection.from, to: state.selection.to });
    }
  }

  batch(): unknown | null {
    const state = this.view?.state;
    const sendable = state && sendableSteps(state);
    if (!sendable) return null;
    this.waiting.sending(sendable.steps.length);
    return { kind: "steps", steps: sendable.steps.map((step) => step.toJSON()) };
  }

  apply(changed: Changed, own: boolean): void {
    const view = this.view;
    if (!view) return;
    const body = changed.body as { steps?: unknown[] };
    const steps = (body.steps ?? []).map((json) => Step.fromJSON(view.state.schema, json));
    this.waiting.changed(steps, own);
    const ids = steps.map(() => (own ? this.key : changed.client));
    view.dispatch(receiveTransaction(view.state, steps, ids, { mapSelectionBackward: true }));
    if (own && this.placeWaits) this.sendPlace();
  }

  peers(peers: readonly Peer[]): void {
    if (this.view) showPeers(this.view, peers);
  }

  selection(): string {
    const state = this.view?.state;
    if (!state) return "";
    return state.doc.textBetween(state.selection.from, state.selection.to, "\n");
  }
}
