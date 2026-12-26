import { MOST_FRAME_BYTES, MOST_QUESTION_CHARS, type Question } from "@notes/contract";
import { say } from "@notes/words";
import type { Outgoing } from "../outgoing";
import type { Editor } from "../page/editor";

/** The most that a person can type for one question. */
export const MOST_TYPED = 4000;
/** There stays room for what the person types, and for what the engine says about the note. */
const MOST_WORDS = MOST_QUESTION_CHARS - 2 * MOST_TYPED;
/** What a question has around its words and its picture, in bytes. */
const ENVELOPE = 1024;

/** What the person asks, with what it is about. */
type Asks = Pick<Question, "text" | "note" | "words" | "sketch" | "ink">;

/** What a question is about: the page in front, or the part of it that the person selected. */
export class Subject {
  /** The selected words. They stay while the person types the question, which ends the selection. */
  private chosen = "";
  private readonly editor: Editor;
  private readonly outgoing: Outgoing;

  constructor(editor: Editor, outgoing: Outgoing) {
    this.editor = editor;
    this.outgoing = outgoing;
  }

  /** Follows the selection. */
  select(words = this.outgoing.selection): void {
    this.chosen = words;
  }

  /** The next question is about the whole page again. */
  release(): void {
    const selection = getSelection();
    if (this.chosen && selection?.rangeCount) selection.collapseToEnd();
    this.chosen = "";
    this.editor.lasso.release();
  }

  get isPart(): boolean {
    return this.chosen !== "" || this.editor.lasso.strokes.length > 0;
  }

  get isEmpty(): boolean {
    return !this.isPart && !this.editor.pictured && !this.editor.markdown.trim();
  }

  /** Whether an agent cannot get all of the words at once. */
  get isLong(): boolean {
    // This is asked with each letter, and nearly no note comes near the limit.
    const written = this.chosen || this.editor.markdown;
    return written.length > MOST_WORDS / 2 && this.words.length > MOST_WORDS;
  }

  private get words(): string {
    return this.outgoing.forAgent(this.chosen);
  }

  /** The question as it goes out. There is none when the picture of the page did not work out. */
  async ask(typed: string, sketch: boolean): Promise<Asks | undefined> {
    const { lasso, pictured } = this.editor;
    const part = lasso.box;
    const whole = say("Read this page and answer it.");
    const text = typed || (this.isPart ? say("What do you make of this?") : whole);
    const words = this.words.slice(0, MOST_WORDS);
    const question = { text, note: this.outgoing.title(), words, sketch };
    if (this.chosen || !(part || pictured)) return question;
    const taken = new TextEncoder().encode(JSON.stringify(question)).length + ENVELOPE;
    const ink = await this.outgoing.picture(MOST_FRAME_BYTES - taken, part).catch(() => undefined);
    return ink ? { ...question, ink } : undefined;
  }
}
