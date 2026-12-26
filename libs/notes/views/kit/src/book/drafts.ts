import type { Body, Changes, EditBase, LeafState, ToNotes, ToView } from "@notes/contract";
import { sameInks } from "../ink/ink";
import { Soon, Waits } from "../time";
import { changes } from "./changes";
import type { Files } from "./files";
import { framesOf } from "./frames";

const QUIET = 250;
const SAVE_WITHIN = 2000;
const PATIENCE = 4000;
const SAVED_WITHIN = 8000;
const SILENCES_BEFORE_UNSAVED = 2;
export const BLANK: Body = { text: "", ink: {}, files: {} };

/** A state of a page that the notebook can find, and what leads from there to what the person had. */
interface Basis {
  readonly epoch: string;
  readonly base: EditBase;
  readonly body: Body;
  readonly restore?: Changes;
}

interface Flight {
  readonly seq: number;
  readonly body: Body;
  readonly frames: readonly ToNotes[];
}

/** A page that a person writes on, until the notebook has all of it. */
interface Draft {
  from: Basis;
  body: Body;
  flights: Flight[];
  readonly soon: Soon;
  patience: ReturnType<typeof setTimeout> | undefined;
  silences: number;
  /** The page has no room for it. It stays as it is until the person goes on. */
  full: boolean;
}

interface Hooks {
  /** The page is not what this view shows. */
  changed(leaf: string): void;
  /** An attachment came back without what is in it. */
  lost(leaf: string): void;
  /** A page can be saved again, or not any more. */
  trouble(): void;
}

/** What is on the pages: what the notebook said last, and what the person wrote since. */
export class Drafts {
  private readonly known = new Map<string, LeafState>();
  private readonly drafts = new Map<string, Draft>();
  private readonly waits = new Waits();
  private epoch = "";
  private seq = 0;
  private inHand: string | undefined;
  private readonly view: string;
  private readonly post: (message: ToNotes) => void;
  private readonly files: Files;
  private readonly hooks: Hooks;

  constructor(view: string, post: (message: ToNotes) => void, files: Files, hooks: Hooks) {
    this.view = view;
    this.post = post;
    this.files = files;
    this.hooks = hooks;
  }

  /** The notebook opened. Its numbers may be new ones, and what was on its way to it may be lost. */
  start(epoch: string, states: readonly LeafState[]): void {
    this.epoch = epoch;
    this.known.clear();
    for (const state of states) this.known.set(state.leaf, state);
    for (const leaf of this.drafts.keys()) this.retry(leaf);
  }

  has(leaf: string): boolean {
    return this.drafts.has(leaf) || this.known.has(leaf);
  }

  /** The pages that are here. */
  get leaves(): string[] {
    return [...this.known.keys(), ...this.drafts.keys()];
  }

  body(leaf: string): Body {
    return this.drafts.get(leaf)?.body ?? this.known.get(leaf)?.body ?? BLANK;
  }

  /** Whether the notebook has everything that it has room for. */
  get settled(): boolean {
    return [...this.drafts.values()].every(
      ({ full, flights, body, from }) => full || (!flights.length && body === from.body),
    );
  }

  /** Why a page is not saved, if it is not. */
  trouble(leaf: string): "full" | "silent" | undefined {
    const draft = this.drafts.get(leaf);
    if (draft?.full) return "full";
    return draft && draft.silences >= SILENCES_BEFORE_UNSAVED ? "silent" : undefined;
  }

  /** Takes a page of the notebook. Says whether it is another one than the view shows. */
  keep(state: LeafState): boolean {
    const known = this.known.get(state.leaf);
    if (known && known.rev >= state.rev) return false;
    this.known.set(state.leaf, state);
    return !this.drafts.has(state.leaf);
  }

  forget(leaf: string): void {
    this.drop(leaf);
    this.known.delete(leaf);
  }

  /** Goes back to what the notebook has. */
  discard(leaf: string): void {
    this.drop(leaf);
    this.hooks.changed(leaf);
  }

  private drop(leaf: string, saved = false): void {
    const draft = this.drafts.get(leaf);
    draft?.soon.cancel();
    clearTimeout(draft?.patience);
    this.drafts.delete(leaf);
    this.waits.tell(leaf, saved);
  }

  private open(leaf: string): Draft {
    const { rev, body } = this.known.get(leaf) ?? { rev: 1, body: BLANK };
    const draft = this.drafts.get(leaf) ?? {
      from: { epoch: this.epoch, base: rev, body },
      body,
      flights: [],
      soon: new Soon(() => this.flush(leaf)),
      patience: undefined,
      silences: 0,
      full: false,
    };
    this.drafts.set(leaf, draft);
    return draft;
  }

  /** While something is under the person's hands, that page stays as they see it. */
  hold(leaf: string): void {
    if (leaf !== this.inHand) this.release();
    this.inHand = leaf;
    this.open(leaf);
  }

  release(): void {
    const leaf = this.inHand;
    this.inHand = undefined;
    if (leaf && !this.drafts.get(leaf)?.soon.waits) this.flush(leaf);
  }

  edited(leaf: string, body: Body): void {
    const draft = this.open(leaf);
    draft.body = { ...body, text: body.text.toWellFormed() };
    if (draft.full) {
      draft.full = false;
      this.hooks.trouble();
    }
    if (draft.flights.length) return;
    if (sameInks(draft.from.body.ink, body.ink)) draft.soon.in(QUIET, SAVE_WITHIN);
    else this.flush(leaf);
  }

  /** Sends what the notebook does not have. The next edit waits for the answer, unless it has to go now. */
  flush(leaf: string, now = false): void {
    const draft = this.drafts.get(leaf);
    if (!draft || draft.full || (draft.flights.length && !now)) return;
    draft.soon.cancel();
    const { epoch } = draft.from;
    const last = draft.flights.at(-1);
    const { base, body, restore }: Basis = last
      ? { epoch, base: { after: last.seq }, body: last.body }
      : draft.from;
    const change = changes(body, draft.body);
    if (!Object.keys(change).length) {
      if (!last) this.settle(leaf, draft);
      return;
    }
    const seq = ++this.seq;
    const frames = framesOf({
      view: this.view,
      leaf,
      seq,
      epoch,
      base,
      ...(restore && { restore }),
      change,
      ...this.files.along(change.files),
    });
    if (!frames) {
      this.refuse(leaf, draft);
      return;
    }
    const flight = { seq, body: draft.body, frames };
    draft.flights.push(flight);
    this.send(leaf, draft, [flight]);
  }

  flushAll(): void {
    for (const leaf of this.drafts.keys()) this.flush(leaf, true);
  }

  private send(leaf: string, draft: Draft, flights = draft.flights): void {
    for (const { frames } of flights) for (const frame of frames) this.post(frame);
    clearTimeout(draft.patience);
    draft.patience = setTimeout(() => {
      if (++draft.silences === SILENCES_BEFORE_UNSAVED) this.hooks.trouble();
      this.send(leaf, draft);
    }, PATIENCE);
  }

  /** Says everything again that the notebook did not answer. */
  retry(leaf: string): void {
    const draft = this.drafts.get(leaf);
    if (!draft) return;
    draft.full = false;
    if (draft.flights.length) this.send(leaf, draft);
    else this.flush(leaf);
    this.hooks.trouble();
  }

  /** Whether the notebook has a page now. Nobody knows as long as it does not answer. */
  async saved(leaf: string, patience = SAVED_WITHIN): Promise<boolean | undefined> {
    this.flush(leaf);
    const draft = this.drafts.get(leaf);
    if (!draft || draft.full) return !draft;
    return this.waits.for(leaf, patience);
  }

  take(answer: Extract<ToView, { type: "saved" | "refused" }>): void {
    const { type, leaf, seq, epoch, rev, body } = answer;
    const draft = this.drafts.get(leaf);
    const at = draft?.flights.findIndex((flight) => flight.seq === seq) ?? -1;
    const flight = draft?.flights[at];
    if (!draft || !flight) return;
    // An edit counts from the one before it, so the answer to the last one says where to go on.
    if (type === "refused" && at + 1 < draft.flights.length) return;
    const silent = this.trouble(leaf) === "silent";
    draft.silences = 0;
    this.known.set(leaf, { leaf, rev, body: body ?? flight.body });
    if (type === "refused") {
      const had = draft.flights.find((other) => other.seq === answer.seen) ?? draft.from;
      draft.from = { epoch, base: rev, body: had.body, restore: changes(answer.body, had.body) };
      draft.flights = [];
    } else {
      draft.from = { epoch, base: body ? { after: seq } : rev, body: flight.body };
      draft.flights.splice(0, at + 1);
    }
    if (!draft.flights.length) clearTimeout(draft.patience);
    if (type === "refused" && answer.full && draft.body === flight.body) this.refuse(leaf, draft);
    else this.flush(leaf);
    if (silent) this.hooks.trouble();
    if (type === "saved" && answer.lost) this.hooks.lost(leaf);
  }

  private refuse(leaf: string, draft: Draft): void {
    draft.full = true;
    this.waits.tell(leaf, false);
    this.hooks.trouble();
  }

  private settle(leaf: string, draft: Draft): void {
    if (this.inHand === leaf) return;
    this.drop(leaf, true);
    if (this.known.get(leaf)?.body !== draft.body) this.hooks.changed(leaf);
  }
}
