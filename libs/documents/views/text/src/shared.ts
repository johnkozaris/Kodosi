import { type Bar, type Fit, redoKey, undoKey } from "@documents/bar";
import { type Client, type Editor, type Person, type Sent, Status } from "@documents/client";
import type { Changed, Peer } from "@documents/contract";
import { redo, redoDepth, undo, undoDepth } from "prosemirror-history";
import type { Node as ProseNode } from "prosemirror-model";
import type { Command, Plugin, Transaction } from "prosemirror-state";
import { type EditorProps, EditorView } from "prosemirror-view";
import { textKeys } from "./keys";
import { LiveText } from "./live";
import { peersPlugin, showPeers } from "./marks";
import "./text.css";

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
  private text: LiveText | undefined;
  private canEdit = false;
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
    const all = [...textKeys(keys), peersPlugin(), ...plugins];
    const lost = this.text?.reopen(doc, all, sent);
    if (lost !== undefined) this.status.kept(lost);
    this.text ??= new LiveText(doc, all, crypto.randomUUID());
    const text = this.text;
    this.view?.destroy();
    this.canEdit = person.canEdit;
    this.view = new EditorView(this.holder, {
      ...props,
      state: text.state,
      attributes: { ...attributes, role: "textbox" },
      editable: () => this.canEdit,
      dispatchTransaction: (transaction) => this.dispatch(text, transaction),
    });
    if (this.canEdit) this.showKeys(this.view);
    else this.bar.show(null);
  }

  closed(): void {
    this.canEdit = false;
    this.view?.setProps({});
    this.bar.show(null);
  }

  private dispatch(text: LiveText, transaction: Transaction): void {
    this.view?.updateState(text.apply(transaction));
    if (transaction.docChanged) this.client.pull();
    if (transaction.docChanged || transaction.selectionSet) this.sendPlace(text);
    this.bar.update();
  }

  private sendPlace(text: LiveText): void {
    this.placeWaits = text.waits;
    const { from, to } = text.state.selection;
    if (!this.placeWaits) this.client.place({ from, to });
  }

  batch(): unknown | null {
    const steps = this.text?.batch();
    return steps ? { kind: "steps", steps } : null;
  }

  apply(changed: Changed, own: boolean): void {
    if (!this.text) return;
    const { steps } = changed.body as { steps: unknown[] };
    this.view?.dispatch(this.text.received(steps, changed.client, own));
    if (own && this.placeWaits) this.sendPlace(this.text);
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
