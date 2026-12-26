import { say } from "@notes/words";
import { button, composingKey, label, make } from "../dom";
import { glyph } from "../signs";

/** The most that a person can type for one question. */
export const MOST_TYPED = 4000;
const TALLEST = 120;

interface Hooks {
  /** What the field says while nothing is typed. */
  hint(): string;
  /** Whether there is somebody to ask now, and something to ask, `typed` or not. */
  ready(typed: boolean): boolean;
  /** Says whether the question is on its way. */
  send(words: string): Promise<boolean>;
  sent(): void;
  /** The bar needs more room now, or less. */
  changed(): void;
}

/** What a person types for an agent, and the key that sends it. Both stand in a bar at the foot of a page. */
export class AskLine {
  readonly words = document.createElement("textarea");
  readonly key = button("dock-ask");
  private readonly bar: HTMLElement;
  private readonly name = make("span", "");
  private readonly hooks: Hooks;
  private sending = false;

  constructor(bar: HTMLElement, hooks: Hooks) {
    this.bar = bar;
    this.hooks = hooks;
    const { words, key } = this;
    words.className = "dock-words";
    words.rows = 1;
    words.maxLength = MOST_TYPED;
    words.enterKeyHint = "send";
    words.addEventListener("input", () => {
      this.fit();
      this.refresh();
    });
    words.addEventListener("keydown", (event) => {
      if (event.key !== "Enter" || event.shiftKey || composingKey(event)) return;
      event.preventDefault();
      event.stopPropagation();
      void this.send();
    });
    key.append(this.name, glyph("send"));
    key.addEventListener("click", () => void this.send());
  }

  get hasKeyboard(): boolean {
    return document.activeElement === this.words;
  }

  focus(): void {
    this.words.focus({ preventScroll: true });
  }

  private get typed(): string {
    return this.words.value.trim();
  }

  private get ready(): boolean {
    return !this.sending && this.hooks.ready(this.typed !== "");
  }

  /** What there is to ask about may be something else now. This runs for each letter. */
  refresh(): void {
    const { words, key, name, sending } = this;
    const hint = this.hooks.hint();
    if (words.placeholder !== hint) {
      words.placeholder = hint;
      words.setAttribute("aria-label", hint);
    }
    const ask = sending ? say("Sending…") : say("Ask");
    if (name.textContent !== ask) {
      name.textContent = ask;
      label(key, ask);
      key.toggleAttribute("data-sending", sending);
    }
    key.disabled = !this.ready;
  }

  write(text: string): void {
    this.words.value = text;
    this.fit();
    this.refresh();
  }

  async send(): Promise<void> {
    if (!this.ready) return;
    const { words } = this;
    const asked = words.value;
    this.sending = true;
    this.refresh();
    const sent = await this.hooks.send(this.typed);
    this.sending = false;
    // What the person wrote meanwhile is for the next question.
    const next = words.value.startsWith(asked) ? words.value.slice(asked.length) : words.value;
    this.write(sent ? next.trimStart() : words.value);
    if (!sent) return;
    if (!words.value) words.blur();
    this.hooks.sent();
  }

  /** Gives the words the room that they need. When they need a second line, they stand above the keys. */
  fit(): void {
    const { bar, words } = this;
    const { offsetHeight: before } = bar;
    if (!words.offsetHeight) return;
    words.style.blockSize = "";
    bar.removeAttribute("data-wide");
    bar.toggleAttribute("data-wide", words.scrollHeight > words.clientHeight);
    words.style.blockSize = `${Math.min(TALLEST, words.scrollHeight)}px`;
    if (bar.offsetHeight !== before) this.hooks.changed();
  }
}
