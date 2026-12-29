import type { Sent } from "@documents/client";
import type { Changed } from "@documents/contract";
import { collab, receiveTransaction, sendableSteps } from "prosemirror-collab";
import type { Node as ProseNode } from "prosemirror-model";
import { EditorState, type Plugin, type Transaction } from "prosemirror-state";
import { Step, Transform } from "prosemirror-transform";
import { carry } from "./carry";

/** What the host took, for who follows the transaction that shows it. */
export interface Taken {
  steps: readonly Step[];
  /** The text that the host had before. */
  before: ProseNode;
  own: boolean;
  rev: number;
  /** The revision that another program had read before it wrote this. */
  read: number | undefined;
}

export const TAKEN = "taken";

/** A text that people write together: its words here, and which of them the host has. */
export class LiveText {
  state: EditorState;
  private readonly client: string;
  private confirmed: ProseNode;
  private onTheWay = 0;

  constructor(doc: ProseNode, plugins: readonly Plugin[], client: string) {
    this.client = client;
    this.confirmed = doc;
    this.state = this.opened(doc, plugins);
  }

  private opened(doc: ProseNode, plugins: readonly Plugin[]): EditorState {
    // The marks of other people read what waits, so this plugin comes first.
    return EditorState.create({ doc, plugins: [collab({ clientID: this.client }), ...plugins] });
  }

  private waiting(): readonly Step[] {
    return sendableSteps(this.state)?.steps ?? [];
  }

  /** Whether the host still has to take something. */
  get waits(): boolean {
    return this.waiting().length > 0;
  }

  /** Goes on in the file as it is now. Returns the words that no longer fit. */
  reopen(doc: ProseNode, plugins: readonly Plugin[], sent: Sent): string | undefined {
    const { steps, lost } = carry(this.confirmed, this.waiting(), this.onTheWay, sent, doc);
    this.confirmed = doc;
    this.onTheWay = 0;
    this.state = this.opened(doc, plugins);
    const transaction = this.state.tr.setMeta("addToHistory", false);
    for (const step of steps) transaction.step(step);
    if (steps.length > 0) this.apply(transaction);
    return lost;
  }

  /** The words that the host may lack when the file no longer has this text. */
  left(sent: Sent): string | undefined {
    return carry(this.confirmed, this.waiting(), this.onTheWay, sent, null).lost;
  }

  apply(transaction: Transaction): EditorState {
    this.state = this.state.apply(transaction);
    return this.state;
  }

  /** What to send now. The next own change that the host tells of answers it. */
  batch(): unknown[] | null {
    const steps = this.waiting();
    this.onTheWay = steps.length;
    return steps.length > 0 ? steps.map((step) => step.toJSON()) : null;
  }

  /** What the host took from someone, as a change of the text here. */
  received(json: readonly unknown[], { rev, read, client }: Changed, own: boolean): Transaction {
    const steps = json.map((step) => Step.fromJSON(this.state.schema, step));
    const taken: Taken = { steps, before: this.confirmed, own, rev, read };
    const clients = steps.map(() => (own ? this.client : client));
    const transaction = receiveTransaction(this.state, steps, clients, {
      mapSelectionBackward: true,
    });
    // Keep the old base until every step of the batch succeeds.
    const accepted = new Transform(this.confirmed);
    for (const step of steps) accepted.step(step);
    this.confirmed = accepted.doc;
    if (own) this.onTheWay = 0;
    return transaction.setMeta(TAKEN, taken);
  }
}
