import { expect, test } from "bun:test";
import type { Status } from "@documents/client";
import type { Changed } from "@documents/contract";
import { LiveText } from "@documents/text";
import { Node as ProseNode } from "prosemirror-model";
import { Step } from "prosemirror-transform";
import { lostIn, lostLines, putBack } from "./lost";
import { schema } from "./schema";

const THEM = "file:script";

function docOf(...lines: string[]): ProseNode {
  const nodes = lines.map((line) => ({
    type: "line",
    ...(line && { content: [{ type: "text", text: line }] }),
  }));
  return ProseNode.fromJSON(schema, { type: "doc", content: nodes });
}

function linesOf(doc: ProseNode): string[] {
  return Array.from({ length: doc.childCount }, (_, line) => doc.child(line).textContent);
}

/** Ana's page, and the host with the same file. */
class Rig {
  readonly text: LiveText;
  private host: ProseNode;
  private rev = 0;

  constructor(...lines: string[]) {
    this.host = docOf(...lines);
    this.text = new LiveText(this.host, [lostLines({} as Status)], "ana");
  }

  /** Where the words of a line start and end. */
  private place(doc: ProseNode, line: number): { from: number; to: number } {
    let from = 1;
    for (let before = 0; before < line; before++) from += doc.child(before).nodeSize;
    return { from, to: from + doc.child(line).content.size };
  }

  /** Ana writes these words in place of a part of a line. */
  type(line: number, words: string, start = 0, end = Number.POSITIVE_INFINITY): void {
    const { from, to } = this.place(this.text.state.doc, line);
    const { tr } = this.text.state;
    this.text.apply(tr.insertText(words, Math.min(from + start, to), Math.min(from + end, to)));
  }

  /** The host takes what waits in the page. Returns the revision. */
  take(): number {
    const steps = this.text.batch();
    if (steps) this.told(steps, "ana");
    return this.rev;
  }

  private told(steps: unknown[], client: string, read?: number): void {
    for (const step of steps) {
      this.host = Step.fromJSON(schema, step).apply(this.host).doc ?? this.host;
    }
    const body = { steps } as Changed["body"];
    const told: Changed = { rev: ++this.rev, author: "", client, seq: 0, body };
    if (read !== undefined) told.read = read;
    this.text.apply(this.text.received(steps, told, client === "ana"));
  }

  /** Someone else, or a program that had read this revision, writes lines or takes them away. */
  write(lines: Record<number, string | null>, read?: number, client = THEM): void {
    const steps = Object.entries(lines).map(([number, words]) => {
      const line = Number(number);
      const { from, to } = this.place(this.host, line);
      if (words !== null) {
        const slice = words ? { slice: { content: [{ type: "text", text: words }] } } : {};
        return { stepType: "replace", from, to, ...slice };
      }
      return line + 1 < this.host.childCount
        ? { stepType: "replace", from, to: this.place(this.host, line + 1).from }
        : { stepType: "replace", from: from - 2, to };
    });
    this.told(steps.reverse(), client, read);
  }

  get lines(): string[] {
    return linesOf(this.text.state.doc);
  }

  get lost(): string[] {
    return lostIn(this.text.state).map(({ words }) => words);
  }

  putBack(): void {
    this.text.apply(putBack(this.text.state));
  }

  /** The page and the host say the same once the host has everything. */
  get saved(): string[] {
    this.take();
    expect(this.text.waits).toBe(false);
    expect(linesOf(this.host)).toEqual(this.lines);
    return this.lines;
  }
}

test("a line that a program wrote over without having read it waits until it is put back", () => {
  const rig = new Rig("a", "b", "c");
  rig.type(1, "mine");
  rig.take();
  rig.write({ 0: "a much longer line" }, undefined, "ben");
  rig.write({ 0: "A", 1: "theirs" }, 0);
  expect(rig.lost).toEqual(["mine"]);
  expect(rig.saved).toEqual(["A", "theirs", "c"]);
  // It stays while others go on, and finds its place again.
  rig.write({ 0: null }, undefined, "ben");
  rig.type(0, "!", 6);
  expect(rig.lost).toEqual(["mine"]);
  rig.putBack();
  expect(rig.lost).toEqual([]);
  expect(rig.saved).toEqual(["mine", "c"]);
});

test("nothing is said of lines that the program had read, that others wrote or that nobody took", () => {
  const rig = new Rig("a", "b", "c", "d");
  rig.type(1, "mine");
  const read = rig.take();
  rig.write({ 1: "theirs" }, read);
  rig.write({ 3: "ben" }, undefined, "ben");
  rig.write({ 3: "theirs" }, read);
  rig.type(0, "mine too");
  rig.take();
  rig.write({ 1: null, 2: "C" }, read);
  expect(rig.lost).toEqual([]);
  expect(rig.saved).toEqual(["mine too", "C", "theirs"]);
});

test("words that were on their way to the host do not come behind what the program wrote", () => {
  for (const read of [0, 1]) {
    const rig = new Rig("a", "b", "c");
    rig.type(1, "hello wor");
    rig.take();
    rig.type(1, "ld", 9);
    rig.type(1, "oh ", 0, 0);
    rig.write({ 1: "theirs" }, read);
    expect(rig.lost).toEqual(["oh hello world"]);
    expect(rig.saved).toEqual(["a", "theirs", "c"]);
    // Whoever writes the line once more has what they wanted.
    rig.type(1, "oh hello world");
    expect(rig.lost).toEqual([]);
  }
});

test("lines that the program took away come back where they were", () => {
  for (const line of [0, 1, 2]) {
    const rig = new Rig("a", "", "c");
    rig.type(line, "mine");
    rig.take();
    const before = rig.lines;
    rig.write({ [line]: null }, 0);
    expect(rig.lines).toHaveLength(2);
    expect(rig.lost).toEqual(["mine"]);
    rig.putBack();
    expect(rig.saved).toEqual(before);
  }
});

test("a word that was taken out of a line belongs to the line, a line that was taken out to no other", () => {
  const rig = new Rig("one two three", "b", "c");
  rig.type(0, "", 4, 8);
  rig.take();
  rig.write({ 0: "one two 3" }, 0);
  expect(rig.lost).toEqual(["one three"]);

  const other = new Rig("a", "b", "c");
  const { tr } = other.text.state;
  other.text.apply(tr.delete(4, 7));
  expect(other.lines).toEqual(["a", "c"]);
  other.take();
  other.write({ 1: "C" }, 0);
  expect(other.lost).toEqual([]);
});
