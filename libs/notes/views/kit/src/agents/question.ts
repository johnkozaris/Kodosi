import { MOST_FRAME_BYTES, type Target } from "@notes/contract";
import { say } from "@notes/words";
import { button, icon, label, make } from "../dom";

/** The handwriting that can go with a question. */
export interface InkReference {
  readonly selected: boolean;
  /** It as a PNG in base64 of at most so many letters. */
  load(most: number): Promise<string>;
}

/** What the person asks an agent, or begins to write in its chat. */
export interface Asking {
  readonly target: Target;
  readonly text: string;
  readonly ink?: string | undefined;
}

export interface QuestionHooks {
  targets(): readonly Target[];
  /** Whom the person asked last. */
  last(): string | undefined;
  /** The words that are selected, or else those of the whole note. */
  words(): string;
  ink(): InkReference | undefined;
  draft?: ((asking: Asking) => Promise<boolean>) | undefined;
  newSession?: (() => void) | undefined;
}

const MOST_TYPED = 4000;
const MOST_WORDS = 100_000;

/** Words for an agent. The empty lines where a person writes by hand say nothing to it. */
export function withoutGaps(words: string): string {
  return words.trim().replace(/\n{3,}/g, "\n\n");
}

function pill(sign: SVGSVGElement, name: string, on: boolean, run: () => void): HTMLButtonElement {
  const key = button("pill");
  key.append(sign, make("span", "clip", name));
  key.setAttribute("aria-pressed", String(on));
  key.addEventListener("click", run);
  return key;
}

/** What a person asks about a note, and whom. */
export class QuestionForm {
  readonly root = make("div", "question");
  private readonly who = make("div", "pill-grid");
  private readonly field = document.createElement("textarea");
  private readonly along = make("div", "pill-grid");
  private readonly preview = document.createElement("img");
  private readonly status = make("p", "pop-empty");
  private readonly send = button("word-key primary", say("Ask"));
  private readonly draft = button("word-key", say("Draft in chat"));
  private readonly hooks: QuestionHooks;
  /** Whom the person asks. When that agent goes away, the words go to nobody else. */
  private chosen = "";
  /** The words of the note, when there is ink and the field does not hold them. */
  private words = "";
  private ink: { readonly selected: boolean; on: boolean; png?: string } | undefined;
  private sketch = false;
  private busy = false;
  private opening = 0;

  constructor(hooks: QuestionHooks, ask: (asking: Asking) => void, close: () => void) {
    this.hooks = hooks;
    this.field.rows = 2;
    this.field.addEventListener("input", () => this.draw());
    this.preview.alt = say("Ink");
    this.status.setAttribute("role", "status");
    this.send.addEventListener("click", () => {
      const { asking } = this;
      if (asking) ask(asking);
    });
    this.draft.addEventListener("click", async () => {
      const { asking } = this;
      if (!asking) return;
      this.busy = true;
      this.draw();
      const opened = await hooks.draft?.(asking);
      this.busy = false;
      if (opened) close();
      else {
        const { name } = asking.target;
        this.status.textContent = say("Could not open the chat with {name}.", { name });
      }
      this.draw();
    });
    const keys = make("div", "question-keys");
    keys.append(this.send, ...(hooks.draft ? [this.draft] : []));
    this.root.append(this.who, this.field, this.along, this.preview, this.status, keys);
  }

  open(): void {
    const reference = this.hooks.ink();
    const words = withoutGaps(this.hooks.words()).slice(0, MOST_WORDS);
    this.ink = reference && { selected: reference.selected, on: true };
    this.words = reference ? words : "";
    this.field.value = reference ? "" : words;
    this.field.maxLength = MOST_TYPED + this.field.value.length;
    this.sketch = false;
    this.busy = false;
    this.status.textContent = "";
    if (!this.target) this.chosen = "";
    this.draw();
    if (reference) void this.load(reference);
  }

  focus(): void {
    this.field.focus({ preventScroll: true });
  }

  /** The words and the ink go together in one frame. */
  private async load(reference: InkReference): Promise<void> {
    const opening = ++this.opening;
    const words = new TextEncoder().encode(JSON.stringify(this.words)).length;
    const png = await reference
      .load(MOST_FRAME_BYTES - words - 4 * MOST_TYPED)
      .catch(() => undefined);
    if (opening !== this.opening || !this.ink) return;
    if (png) this.ink.png = png;
    else {
      this.ink.on = false;
      this.status.textContent = say("Could not attach {name}", { name: say("Ink") });
    }
    this.draw();
  }

  private get target(): Target | undefined {
    return this.hooks.targets().find(({ id }) => id === this.chosen);
  }

  private get text(): string {
    const typed = this.field.value.trim();
    const wish = this.sketch ? say("Make a sketch for Notes and show it on the canvas.") : "";
    const text = [wish, typed, this.words].filter(Boolean).join("\n\n");
    return text || (this.ink?.on ? say("Read my handwritten note.") : "");
  }

  /** What goes out, once all of it is there. */
  private get asking(): Asking | undefined {
    const { target, text } = this;
    const ink = this.ink?.on ? this.ink.png : undefined;
    const waits = this.busy || (this.ink?.on && !ink);
    if (!target || waits || !(ink || this.field.value.trim() || this.words)) return undefined;
    return { target, text, ink };
  }

  /** Draws all that changes. The field stays as the person writes it. */
  draw(): void {
    const { ink } = this;
    const known = this.hooks.targets();
    this.chosen ||= this.hooks.last() ?? known[0]?.id ?? "";
    const targets = known.map((each) =>
      pill(icon(each.session ? "terminal" : "dosi"), each.name, each === this.target, () => {
        this.chosen = each.id;
        this.draw();
      }),
    );
    const { newSession } = this.hooks;
    if (newSession) {
      const key = button("pill");
      key.append(icon("plus"), make("span", "", say("New session…")));
      key.addEventListener("click", newSession);
      targets.push(key);
    }
    const nobody = say("Sign in to Kodosi on this device and a computer to use agent chats.");
    this.who.replaceChildren(...(targets.length ? targets : [make("p", "pop-empty", nobody)]));

    const sketch = pill(icon("pen"), say("Ask for a sketch"), this.sketch, () => {
      this.sketch = !this.sketch;
      this.draw();
    });
    const name = ink?.selected ? say("Include selected ink") : say("Include page ink");
    const drawn =
      ink &&
      pill(icon(ink.on ? "checked" : "checkbox"), name, ink.on, () => {
        ink.on = !ink.on && !!ink.png;
        this.draw();
      });
    this.along.replaceChildren(...(drawn ? [drawn] : []), sketch);

    label(
      this.field,
      this.sketch ? say("What should the agent draw?") : say("Ask about your note or ink…"),
    );
    this.field.placeholder = this.field.getAttribute("aria-label") ?? "";
    this.field.disabled = this.busy;
    const png = ink?.on ? ink.png : undefined;
    this.preview.hidden = !png;
    if (png) this.preview.src = `data:image/png;base64,${png}`;
    this.send.disabled = this.draft.disabled = !this.asking;
  }
}
