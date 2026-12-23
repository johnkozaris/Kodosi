import type { Sent } from "./client";

export interface Group<Part> {
  kind: "group";
  changes: (Part | Group<Part>)[];
}

/** The single changes in a change, in their order. */
export function partsOf<Part extends { kind: string }>(change: Part | Group<Part>): Part[] {
  return "changes" in change ? change.changes.flatMap(partsOf) : [change];
}

/** The changes that the host has not answered yet. It gets everything that waits as one change. */
export class Outbox<Part extends { kind: string }> {
  private sent: Part[] = [];
  private queued: Part[] = [];

  add(...changes: Part[]): void {
    this.queued.push(...changes);
  }

  unanswered(): Part[] {
    return [...this.sent, ...this.queued];
  }

  /** What to send now, with changes that are kept elsewhere until the answer comes. */
  batch(others: readonly Part[] = []): Part | Group<Part> | null {
    if (this.sent.length === 0) {
      this.sent = this.queued;
      this.queued = [];
    }
    const [first, ...rest] = [...this.sent, ...others];
    if (!first) return null;
    return rest.length === 0 ? first : { kind: "group", changes: [first, ...rest] };
  }

  answered(): void {
    this.sent = [];
  }

  /** Drops what a newly opened file has or may have; says whether something may be lost. */
  loaded(sent: Sent): boolean {
    const doubtful = sent === "refused" || sent === "unknown";
    const dropped = doubtful && this.sent.length > 0;
    if (doubtful || sent === "taken") this.sent = [];
    return dropped;
  }

  clear(): void {
    this.sent = [];
    this.queued = [];
  }

  move(move: (change: Part) => Part | null): void {
    const moved = (changes: Part[]) => changes.flatMap((change) => move(change) ?? []);
    this.sent = moved(this.sent);
    this.queued = moved(this.queued);
  }
}
