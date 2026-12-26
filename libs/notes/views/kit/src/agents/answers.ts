import { say } from "@notes/words";
import type { Said } from "../bars/said";
import type { Answered, Book } from "../book/book";
import type { Front } from "../front";
import type { Outgoing } from "../outgoing";
import type { Editor } from "../page/editor";

interface Parts {
  readonly book: Book;
  readonly editor: Editor;
  readonly outgoing: Outgoing;
  readonly said: Said;
  readonly front: Front;
  /** Whether the person has the page before them, with nothing over it. */
  uncovered(): boolean;
}

/** The answers that nobody has seen yet, by the page that they stand on. */
export class Answers {
  private readonly unseen = new Map<string, Answered>();
  private readonly parts: Parts;

  constructor(parts: Parts) {
    this.parts = parts;
  }

  /** An answer shows once the notebook has what the person writes at the moment, however long that is. */
  async take(answer: Answered): Promise<void> {
    const { book, said } = this.parts;
    if (!(await book.drafts.saved(answer.leaf, Infinity))) return;
    this.unseen.set(answer.leaf, answer);
    this.look();
    said.rest();
  }

  /** Another notebook is here. */
  forget(): void {
    this.unseen.clear();
  }

  /** The last one, as the line below the page says it. */
  get news() {
    const { book, editor, front, outgoing } = this.parts;
    const answer = [...this.unseen.values()].findLast(
      ({ leaf }) => leaf.startsWith("day:") || book.page(leaf),
    );
    if (!answer) return undefined;
    const { leaf, name } = answer;
    const run = () => {
      front.select(leaf);
      editor.showAnswer();
    };
    const words =
      leaf === front.leaf
        ? say("{name} answered", { name })
        : say("{name} answered in “{note}”", { name, note: outgoing.title(leaf) });
    return { words, show: { label: say("Show"), run } };
  }

  /** An answer that the person has before them is no news any more. For a moment they can take it off again. */
  look(): void {
    const { book, editor, front, said, uncovered } = this.parts;
    const answer = this.unseen.get(front.leaf);
    if (!answer || !uncovered() || !editor.answerShows) return;
    this.unseen.delete(answer.leaf);
    const run = () => {
      editor.letGo();
      book.takeOff(answer);
    };
    said.tell(say("{name} answered", { name: answer.name }), { label: say("Undo"), run });
  }
}
