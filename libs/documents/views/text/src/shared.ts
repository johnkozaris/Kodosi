import { type Bar, type Fit, redoKey, undoKey } from "@documents/bar";
import { type Client, type Editor, type Person, type Sent, Status } from "@documents/client";
import type { Changed, Peer } from "@documents/contract";
import { redo, redoDepth, undo, undoDepth } from "prosemirror-history";
import type { Node as ProseNode } from "prosemirror-model";
import { type Command, EditorState, type Plugin, type Transaction } from "prosemirror-state";
import { type EditorProps, EditorView } from "prosemirror-view";
import { peersPlugin, showPeers } from "./marks";
import { received, stepsIn, textPlugins, unsentSteps } from "./steps";
import "./text.css";
import { Waiting } from "./waiting";

/** The text of a file and how a page edits it. */
export interface Opened extends EditorProps {
  doc: ProseNode;
  keys: Readonly<Record<string, Command>>;
  plugins: readonly Plugin[];
  attributes: Readonly<Record<string, string>>;
}

/** The editor of a file that is one text. What someone types in it stays until the file has it. */
export abstract class SharedText<Snapshot> implements Editor {
  readonly status: Status;
  protected readonly client: Client;
  protected abstract readonly bar: Bar;
  protected abstract readonly holder: HTMLElement;
  protected view: EditorView | undefined;
  private canEdit = false;
  private readonly key = crypto.randomUUID();
  private readonly waiting = new Waiting();
  private placeWaits = false;

  constructor(root: HTMLElement, client: Client) {
    this.client = client;
    this.status = new Status(root);
  }

  protected abstract open(snapshot: Snapshot): Opened;

  /** Fills the bar for someone who may change the text. */
  protected abstract showKeys(view: EditorView): void;

  load(snapshot: unknown, person: Person, sent: Sent): void {
    const { doc, keys, plugins, attributes, ...props } = this.open(snapshot as Snapshot);
    let state = EditorState.create({
      doc,
      plugins: [...textPlugins(this.key, keys), peersPlugin(), ...plugins],
    });
    const { steps, lost } = this.waiting.loaded(doc, this.view?.state, sent);
    if (steps.length > 0) {
      const transaction = state.tr.setMeta("addToHistory", false);
      for (const step of steps) transaction.step(step);
      state = state.apply(transaction);
    }
    if (lost !== undefined) this.status.kept(lost);
    this.view?.destroy();
    this.canEdit = person.canEdit;
    this.view = new EditorView(this.holder, {
      ...props,
      state,
      attributes: { ...attributes, role: "textbox" },
      editable: () => this.canEdit,
      dispatchTransaction: (transaction) => this.dispatch(transaction),
    });
    if (this.canEdit) this.showKeys(this.view);
    else this.bar.show(null);
  }

  closed(): void {
    this.canEdit = false;
    this.view?.setProps({});
    this.bar.show(null);
  }

  private dispatch(transaction: Transaction): void {
    const view = this.view;
    if (!view) return;
    view.updateState(view.state.apply(transaction));
    if (transaction.docChanged) this.client.pull();
    if (transaction.docChanged || transaction.selectionSet) this.sendPlace(view.state);
    this.bar.update();
  }

  private sendPlace(state: EditorState): void {
    this.placeWaits = unsentSteps(state) !== null;
    const { from, to } = state.selection;
    if (!this.placeWaits) this.client.place({ from, to });
  }

  batch(): unknown | null {
    const steps = this.view && unsentSteps(this.view.state);
    if (!steps) return null;
    this.waiting.sending(steps.length);
    return { kind: "steps", steps };
  }

  apply(changed: Changed, own: boolean): void {
    const view = this.view;
    if (!view) return;
    const steps = stepsIn(view.state, (changed.body as { steps: unknown[] }).steps);
    this.waiting.changed(steps, own);
    view.dispatch(received(view.state, steps, own ? this.key : changed.client));
    if (own && this.placeWaits) this.sendPlace(view.state);
  }

  peers(peers: readonly Peer[]): void {
    if (this.view) showPeers(this.view, peers);
  }

  selection(): string {
    if (!this.view) return "";
    const { doc, selection } = this.view.state;
    return doc.textBetween(selection.from, selection.to, "\n");
  }
}

export function historyKeys(view: EditorView, fits?: Fit) {
  const back = undoKey(() => undo(view.state, view.dispatch));
  const again = redoKey(() => redo(view.state, view.dispatch), fits);
  return {
    keys: [back, again],
    refresh() {
      back.show({ enabled: undoDepth(view.state) > 0 });
      again.show({ enabled: redoDepth(view.state) > 0 });
    },
  };
}
