import type { Status } from "@documents/client";
import { TAKEN, type Taken } from "@documents/text";
import { say } from "@documents/words";
import { sendableSteps } from "prosemirror-collab";
import type { Node as ProseNode } from "prosemirror-model";
import { type EditorState, Plugin, PluginKey, type Transaction } from "prosemirror-state";
import { Mapping, type ReplaceStep, type Step } from "prosemirror-transform";
import { pastedSlice } from "./text";

interface Range {
  from: number;
  to: number;
}

/** A line that was written in this page, and the revision with which the host took it. */
interface Own extends Range {
  rev: number;
}

/** The place of lines that another program wrote over, which had not read them. */
interface Lost extends Range {
  words: string;
  /** The words with a line break, if the program took their line away. */
  back: string;
  /** What has to stand there, if something that was typed meanwhile came behind it. */
  wrote?: string;
}

interface Lines {
  own: readonly Own[];
  lost: readonly Lost[];
}

const key = new PluginKey<Lines>("lost");
const LET_GO = "let go";

function linesIn(doc: ProseNode, from: number, to: number) {
  const lines: (Range & { line: ProseNode })[] = [];
  doc.nodesBetween(from, to, (line, at) => {
    lines.push({ line, from: at + 1, to: at + 1 + line.content.size });
    return false;
  });
  return lines;
}

function meet(one: Range, other: Range): boolean {
  return one.from < other.to && other.from < one.to;
}

function textAt(doc: ProseNode, { from, to }: Range): string {
  return doc.textBetween(from, to, "\n");
}

/** The own lines after a step, which was made here if it has a revision. */
function follow(
  own: readonly Own[],
  step: Step,
  before: ProseNode,
  after: ProseNode,
  rev?: number,
): readonly Own[] {
  const map = step.getMap();
  const moved = own.map((line) => ({
    ...line,
    from: map.map(line.from, 1),
    to: map.map(line.to, -1),
  }));
  const written: Own[] = [];
  if (rev !== undefined) {
    map.forEach((oldFrom, oldTo, from, to) => {
      const known = linesIn(before, oldFrom, oldTo);
      for (const { line, ...place } of linesIn(after, from, to)) {
        // A line that only stands somewhere else now was not written.
        if (!known.some((old) => old.line.eq(line))) written.push({ ...place, rev });
      }
    });
  }
  const anew = ({ from, to }: Own) => written.some((line) => line.from <= from && to <= line.to);
  return [...moved.filter((line) => !anew(line)), ...written].filter(({ from, to }) => from < to);
}

/** The lines here that a program writes over without having read them, with the ones on their way to the host. */
function writtenOver(state: EditorState, own: readonly Own[], { steps, before, read }: Taken) {
  if (read === undefined) return [];
  let here = own;
  let doc = before;
  const waiting = new Mapping();
  for (const step of sendableSteps(state)?.steps ?? []) {
    const after = step.apply(doc).doc ?? doc;
    here = follow(here, step, doc, after, Number.POSITIVE_INFINITY);
    waiting.appendMap(step.getMap());
    doc = after;
  }
  const unread = here.filter(({ rev }) => rev > read);
  // The steps go from the end of the text to its start, so each of them counts in the text before them all.
  return steps.flatMap((step) => {
    const { from, to, slice } = step as ReplaceStep;
    const lines = linesIn(before, from, to).filter((line) => meet(line, { from, to }));
    const [first, last] = [lines[0], lines.at(-1)];
    if (!first || !last) return [];
    const place = { from: waiting.map(first.from, -1), to: waiting.map(last.to, 1) };
    if (!unread.some((line) => meet(line, place))) return [];
    const words = textAt(doc, place);
    const [breakBefore, breakAfter] = slice.size > 0 ? [] : [from < first.from, last.to < to];
    const back = breakBefore ? `\n${words}` : breakAfter ? `${words}\n` : words;
    return [
      { ...place, words, back, wrote: slice.content.textBetween(0, slice.content.size, "\n") },
    ];
  });
}

/** Whether the words stand there again, by whatever hand. */
function standsAgain(doc: ProseNode, lost: Lost): boolean {
  return `\n${textAt(doc, lost)}\n`.includes(`\n${lost.words}\n`);
}

export function lostIn(state: EditorState): readonly Lost[] {
  return key.getState(state)?.lost ?? [];
}

/** Puts the lines back in their places. What the program wrote there goes, and Undo brings it back. */
export function putBack(state: EditorState): Transaction {
  const { tr } = state;
  for (const { from, to, back } of lostIn(state)) {
    tr.replace(tr.mapping.map(from, -1), tr.mapping.map(to, 1), pastedSlice(back));
  }
  return tr.setMeta(key, LET_GO).scrollIntoView();
}

/**
 * Keeps the lines of this page that another program wrote over. The file has what the program wrote,
 * and the page says so until someone puts the lines back, lets them go or has them again.
 */
export function lostLines(status: Status): Plugin<Lines> {
  return new Plugin<Lines>({
    key,
    state: {
      init: () => ({ own: [], lost: [] }),
      apply(transaction, { own, lost }, state) {
        const { mapping, doc } = transaction;
        const moved = (place: Range) => ({
          from: mapping.map(place.from, -1),
          to: mapping.map(place.to, 1),
        });
        const known = transaction.getMeta(key) === LET_GO ? [] : lost;
        const after: Lost[] = known.map(({ wrote: _, ...place }) => ({
          ...place,
          ...moved(place),
        }));
        const took = transaction.getMeta(TAKEN) as Taken | undefined;
        if (took) {
          for (const { wrote, ...place } of writtenOver(state, own, took)) {
            const now = { ...place, ...moved(place) };
            after.push(textAt(doc, now) === wrote ? now : { ...now, wrote });
          }
          let text = took.before;
          for (const step of took.steps) {
            const next = step.apply(text).doc ?? text;
            own = follow(own, step, text, next, took.own ? took.rev : undefined);
            text = next;
          }
        }
        return { own, lost: after.filter((place) => !standsAgain(doc, place)) };
      },
    },
    /** The file keeps what the program wrote. What was typed on the way there is in the notice. */
    appendTransaction(_transactions, _before, state) {
      const mixed = lostIn(state).filter(({ wrote }) => wrote !== undefined);
      if (mixed.length === 0) return null;
      const { tr } = state;
      for (const { from, to, wrote = "" } of mixed) {
        tr.replace(tr.mapping.map(from, -1), tr.mapping.map(to, 1), pastedSlice(wrote));
      }
      return tr.setMeta("addToHistory", false);
    },
    view() {
      let notice: HTMLElement | undefined;
      let shown = "";
      return {
        update(view) {
          const words = lostIn(view.state)
            .map((lines) => lines.words)
            .join("\n");
          if (words === shown) return;
          shown = words;
          notice?.remove();
          notice = words
            ? status.ask(
                say("Another program wrote over your text. Here is what you wrote:"),
                {
                  [say("Put it back")]: () => view.dispatch(putBack(view.state)),
                  [say("Close")]: () => view.dispatch(view.state.tr.setMeta(key, LET_GO)),
                },
                words,
              )
            : undefined;
        },
        /** Another opening of the file no longer has the places. The words stay. */
        destroy() {
          notice?.remove();
          if (shown) status.kept(shown);
        },
      };
    },
  });
}
