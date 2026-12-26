import type { Asked, Target } from "@notes/contract";
import { say } from "@notes/words";
import { button, composingKey, isOpen, label, make, pickRow, popover, toolButton } from "../dom";
import { plainTextOf } from "../page/lines";
import { glyph, icon, mark } from "../signs";
import { MOST_TYPED, type Subject } from "./subject";

export type Answered = Extract<Asked, { state: "answered" }>;

interface Hooks {
  /** Sends a question. Says whether it is on its way. */
  ask(target: Target, words: string, sketch: boolean): Promise<boolean>;
  /** Sends a question that failed once more, as it was, to the one that the page names now. */
  again(id: string, target: string): void;
  /** The person needs a question no more. */
  done(id: string): void;
  /** Puts an answer below everything on the page. */
  append(ask: Answered): Promise<void>;
  /** An answer came for another page than the one in front. */
  answered(ask: Answered): void;
  open?: ((ask: Asked) => void) | undefined;
  newSession?: (() => void) | undefined;
  /** The person wants another kind of answer from now on. */
  wished(): void;
  changed(): void;
}

type Phase = "working" | "waits" | "answered" | "failed";

/** A question of the page in front, and what is said of it. */
interface Row {
  readonly ask: Asked;
  readonly phase: Phase;
  readonly words: string;
  /** The key that sends it once more. It waits while there is nobody for the question. */
  readonly again?: { readonly words: string; readonly target: string | undefined };
}

const TALLEST = 120;

/** `agent` is the one that was asked, if it can still be asked, and `other` the one that stands on the bar. */
function rowOf(ask: Asked, agent: Target | undefined, other: Target | undefined): Row {
  const { name } = ask;
  const doing = agent?.doing;
  if (ask.state === "failed") {
    const words = agent || !other ? say("Try again") : say("Ask {name}", { name: other.name });
    return { ask, phase: "failed", words: ask.why, again: { words, target: (agent ?? other)?.id } };
  }
  if (ask.state === "answered") {
    const words = `${say("{name} answered", { name })}\n${plainTextOf(ask.text)}`;
    return { ask, phase: "answered", words: words.trim().replace(/\n+/g, "\n") };
  }
  if (doing === "waits") return { ask, phase: "waits", words: say("{name} needs you", { name }) };
  // An agent that does nothing now has not read the question yet.
  const works = doing === "works";
  const words = works ? say("{name} is working…", { name }) : say("Waiting for {name}…", { name });
  return { ask, phase: "working", words };
}

/**
 * The one place to ask an agent, at the foot of the page. The page goes with the question, so a press on
 * Ask is enough. The questions that are open stand above, and all of it folds into the K.
 */
export class Dock {
  readonly root = make("section", "dock");
  readonly agents = popover("dock-agents", say("Agents"), () => this.drawAgents(), "dock-pop");

  private readonly card = make("div", "dock-card float");
  private readonly list = make("div", "dock-asks");
  private readonly long = make(
    "p",
    "dock-long",
    say("This text is too long. Only its beginning fits."),
  );
  private readonly agentKey = button("dock-agent");
  private readonly agentName = make("span", "clip");
  private readonly words = document.createElement("textarea");
  private readonly sketchKey = button("dock-sketch");
  private readonly askKey = button("dock-ask");
  private readonly askName = make("span", "");
  private readonly openKey = button("dock-k float");
  private readonly subject: Subject;
  private readonly hooks: Hooks;

  private targets: readonly Target[] = [];
  private last: string | undefined;
  /** Whom the person sees on the bar. When that agent is gone, nobody else gets the question. */
  private chosen: Target | undefined;
  /** Who could be asked before the person started a session from here. The next new one is theirs. */
  private before: ReadonlySet<string> | undefined;
  private asks: readonly Asked[] = [];
  /** What the rows were drawn from. */
  private drawn = "[]";
  private leaf = "";
  private sending = false;

  constructor(subject: Subject, hooks: Hooks) {
    this.subject = subject;
    this.hooks = hooks;
    this.root.setAttribute("aria-label", say("Ask an agent"));
    this.long.hidden = true;
    this.agentKey.append(mark(), this.agentName, glyph("down"));
    this.agentKey.addEventListener("click", () => {
      if (!this.targets.length) this.start();
    });
    this.agents.addEventListener("click", () => this.agents.hidePopover());
    this.words.className = "dock-words";
    this.words.rows = 1;
    this.words.maxLength = MOST_TYPED;
    this.words.enterKeyHint = "send";
    this.words.addEventListener("input", () => {
      this.fit();
      this.refresh();
    });
    this.words.addEventListener("keydown", (event) => this.key(event));
    this.sketchKey.append(glyph("sketch"), make("span", "", say("Sketch")));
    this.sketch = false;
    label(this.sketchKey, say("Answer with a sketch"));
    this.sketchKey.addEventListener("click", () => {
      this.sketch = !this.sketch;
      this.hooks.wished();
    });
    this.askKey.append(this.askName, glyph("send"));
    this.askKey.addEventListener("click", () => void this.send());
    const foldKey = toolButton("tool dock-fold", "fold", say("Put away"));
    foldKey.addEventListener("click", () => this.fold(true));
    this.openKey.append(mark());
    this.openKey.hidden = true;
    label(this.openKey, say("Ask an agent"));
    this.openKey.addEventListener("click", () => this.fold(false));

    const bar = make("div", "dock-bar");
    bar.append(
      this.agentKey,
      make("span", "sep"),
      this.words,
      this.sketchKey,
      this.askKey,
      foldKey,
    );
    // What is selected on the page stays when a key is pressed. Only the field takes the keyboard.
    this.root.addEventListener("mousedown", (event) => {
      if (event.target !== this.words) event.preventDefault();
    });
    this.card.append(this.list, this.long, bar);
    this.root.append(this.card, this.openKey);
    this.draw();
  }

  fold(folded: boolean): void {
    this.root.toggleAttribute("data-folded", folded);
    this.openKey.hidden = !folded;
    this.card.hidden = folded;
    this.fit();
    this.refresh();
    this.hooks.changed();
  }

  focus(): void {
    this.fold(false);
    this.words.focus({ preventScroll: true });
  }

  get hasKeyboard(): boolean {
    return document.activeElement === this.words;
  }

  /** Others can be asked now, or do something else. */
  offer(targets: readonly Target[], last: string | undefined): void {
    const { before, chosen } = this;
    const started = before && targets.find(({ id }) => !before.has(id));
    if (started) this.before = undefined;
    [this.targets, this.last] = [targets, last];
    this.chosen = started ?? this.find(chosen?.id) ?? chosen ?? this.usual;
    if (isOpen(this.agents)) this.drawAgents();
    this.draw();
  }

  /** A person who comes back finds an agent that is there. */
  renew(): void {
    this.choose(this.target ?? this.usual);
  }

  /** Another page is in front. */
  show(leaf: string): void {
    this.leaf = leaf;
    this.subject.release();
    this.draw();
  }

  /** Takes the questions that are open, about all pages. */
  take(asks: readonly Asked[]): void {
    const before = new Map(this.asks.map((ask) => [ask.id, ask.state]));
    this.asks = asks;
    for (const ask of asks) {
      if (ask.state === "answered" && before.get(ask.id) === "working" && ask.leaf !== this.leaf)
        this.hooks.answered(ask);
    }
    this.draw();
  }

  private find(id: string | undefined): Target | undefined {
    return this.targets.find((target) => target.id === id);
  }

  /** The agent that was asked last, or else the first one. */
  private get usual(): Target | undefined {
    return this.find(this.last) ?? this.targets[0];
  }

  /** Whom a question can go to now. */
  private get target(): Target | undefined {
    return this.find(this.chosen?.id);
  }

  private choose(target: Target | undefined): void {
    this.chosen = target;
    this.draw();
  }

  /** Whether an answer should be a sketch. */
  get sketch(): boolean {
    return this.sketchKey.getAttribute("aria-pressed") === "true";
  }

  set sketch(on: boolean) {
    this.sketchKey.setAttribute("aria-pressed", String(on));
  }

  private draw(): void {
    this.drawAsks();
    const { target, chosen, targets } = this;
    const { newSession } = this.hooks;
    this.root.hidden = !chosen && !newSession && !this.list.childElementCount;
    const name = chosen?.name ?? say("New session…");
    this.agentName.textContent = name;
    label(this.agentKey, name);
    this.agentKey.toggleAttribute("data-gone", !!chosen && !target);
    this.agentKey.disabled = targets.length <= (target ? 1 : 0) && !newSession;
    if (targets.length) this.agentKey.setAttribute("popovertarget", this.agents.id);
    else this.agentKey.removeAttribute("popovertarget");
    this.refresh();
  }

  /** Whether there is somebody to ask now, and something to ask about. */
  private get ready(): boolean {
    const { target, sending, words, subject } = this;
    return !!target && !sending && (words.value.trim() !== "" || !subject.isEmpty);
  }

  /** What the question is about may be something else now, or there may be one. This runs for each letter. */
  refresh(): void {
    if (this.card.hidden) return;
    const { target, chosen, subject, sending, words } = this;
    const about = subject.isPart ? say("Ask about this part") : say("Ask about this page");
    const hint = chosen && !target ? say("Choose another agent") : about;
    if (words.placeholder !== hint) {
      words.placeholder = hint;
      words.setAttribute("aria-label", hint);
    }
    const ask = sending ? say("Sending…") : say("Ask");
    if (this.askName.textContent !== ask) {
      this.askName.textContent = ask;
      label(this.askKey, ask);
      this.askKey.toggleAttribute("data-sending", sending);
    }
    this.askKey.disabled = !this.ready;
    this.long.hidden = !subject.isLong;
  }

  private key(event: KeyboardEvent): void {
    if (composingKey(event)) return;
    if (event.key === "Enter" && !event.shiftKey) void this.send();
    else if (event.key === "Escape") this.words.blur();
    else return;
    event.preventDefault();
    event.stopPropagation();
  }

  async send(): Promise<void> {
    const { target, words } = this;
    if (!target || !this.ready) return;
    this.sending = true;
    this.refresh();
    const sent = await this.hooks.ask(target, words.value.trim(), this.sketch);
    this.sending = false;
    if (sent) {
      words.value = "";
      words.blur();
      this.subject.release();
    }
    this.fit();
    this.refresh();
  }

  /** Gives the words the room that they need. When they need a second line, they stand above the keys. */
  fit(): void {
    const { root, words } = this;
    const { offsetHeight: before } = root;
    if (!words.offsetHeight) return;
    words.style.blockSize = "";
    root.removeAttribute("data-wide");
    root.toggleAttribute("data-wide", words.scrollHeight > words.clientHeight);
    words.style.blockSize = `${Math.min(TALLEST, words.scrollHeight)}px`;
    if (root.offsetHeight !== before) this.hooks.changed();
  }

  private start(): void {
    this.before = new Set(this.targets.map(({ id }) => id));
    this.hooks.newSession?.();
  }

  private drawAgents(): void {
    const rows = this.targets.map((target) => {
      const { name, about, session, doing } = target;
      const sign = icon(session ? "terminal" : "dosi");
      const row = pickRow(sign, name, about, () => this.choose(target));
      if (doing !== "nothing") row.append(make("span", `pick-dot ${doing}`));
      if (target === this.target) row.append(icon("check"));
      row.setAttribute("aria-current", String(target === this.target));
      return row;
    });
    if (this.hooks.newSession)
      rows.push(pickRow(icon("plus"), say("New session…"), "", () => this.start()));
    this.agents.replaceChildren(...rows);
  }

  private drawAsks(): void {
    const rows = this.asks
      .filter(({ leaf }) => leaf === this.leaf)
      .map((ask) => {
        const agent = this.targets.find(({ session }) => session === ask.session);
        return rowOf(ask, agent, this.target);
      });
    // A key that somebody presses stays under the finger as long as its row says the same.
    const drawn = JSON.stringify(rows);
    if (drawn === this.drawn) return;
    this.drawn = drawn;
    this.list.replaceChildren(...rows.map((row) => this.row(row)));
    // Folded away, the K tells what needs the person most.
    const phases = new Set(rows.map(({ phase }) => phase));
    const worst = (["failed", "waits", "answered", "working"] as const).find((phase) =>
      phases.has(phase),
    );
    if (worst) this.openKey.dataset.phase = worst;
    else delete this.openKey.dataset.phase;
    this.hooks.changed();
  }

  private row({ ask, phase, words, again }: Row): HTMLElement {
    const { id, state } = ask;
    const row = make("div", "dock-row");
    row.dataset.phase = phase;
    row.setAttribute("role", "status");
    row.append(make("span", "dock-state"), make("span", "dock-said", words));
    const act = (name: string, run: (key: HTMLButtonElement) => void) => {
      const key = button("dock-act", name);
      key.addEventListener("click", () => run(key));
      row.append(key);
      return key;
    };
    const { open, append, done } = this.hooks;
    if (open) act(say("Open chat"), () => open(ask));
    if (again) {
      const { target } = again;
      act(again.words, () => target && this.hooks.again(id, target)).disabled = !target;
    } else if (state === "answered")
      act(say("Append below"), async (key) => {
        key.disabled = true;
        await append(ask);
        key.disabled = false;
      });
    const stop =
      state === "working"
        ? toolButton("tool dock-stop", "stop", say("Stop"))
        : toolButton("tool dock-stop", "close", say("Dismiss"));
    stop.addEventListener("click", () => done(id));
    row.append(stop);
    return row;
  }
}
