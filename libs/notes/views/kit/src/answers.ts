import type { Artwork, Asked } from "@notes/contract";
import { say } from "@notes/words";
import { base64ToBytes } from "./attachments";
import { button, icon, iconButton, make } from "./dom";
import { plainTextOf } from "./lines";
import { isSketch, readSketch, type Sketch } from "./pencil";

/** What an agent drew for an answer. */
export interface Drawn {
  readonly name: string;
  readonly data: string;
  readonly sketch: Sketch | undefined;
}

export interface Answer {
  readonly by: string;
  readonly text: string;
  readonly drawn: Drawn | undefined;
}

interface Hooks {
  /** Whether the agent of this session waits for the person. */
  waits(session: string | undefined): boolean;
  picture(id: string): Promise<string | undefined>;
  append(answer: Answer): Promise<boolean>;
  /** The sketch that the question was about, if it can take another one now. */
  replaces(sketch: string): ((drawn: Sketch) => void) | undefined;
  again(id: string): void;
  done(id: string): void;
  open?: ((session: string | undefined, name: string) => void) | undefined;
  tell(words: string): void;
  changed(): void;
}

/** How far the last question of the page is, and the answer to it. */
export class Answers {
  readonly root = make("section", "answer");
  private readonly hooks: Hooks;
  private asks: readonly Asked[] = [];
  private leaf = "";
  private drawn: (Drawn & { readonly of: string }) | undefined;
  /** The answer whose picture is on its way, and the one whose picture did not come. */
  private loading = "";
  private lost = "";

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.hidden = true;
    this.root.setAttribute("aria-live", "polite");
    this.root.setAttribute("aria-label", say("AI agents"));
  }

  take(asks: readonly Asked[]): void {
    const before = new Map(this.asks.map((ask) => [ask.id, ask.state]));
    this.asks = asks;
    for (const { id, name, leaf, state } of asks) {
      if (before.get(id) !== "working") continue;
      if (state === "sent") this.hooks.tell(say("Sent to {name}", { name }));
      else if (state === "answered" && leaf !== this.leaf)
        this.hooks.tell(say("Reply ready from {name}", { name }));
    }
    this.draw();
  }

  show(leaf: string): void {
    this.leaf = leaf;
    this.draw();
  }

  /** The agents do something else now. */
  refresh(): void {
    if (this.shown?.state === "working") this.draw();
  }

  private get shown(): Asked | undefined {
    return this.asks.findLast(({ leaf, state }) => leaf === this.leaf && state !== "sent");
  }

  private draw(): void {
    const ask = this.shown;
    this.root.hidden = !ask;
    this.root.replaceChildren();
    if (ask) {
      const title = make("span", "answer-by");
      title.append(icon("agent"), make("span", "clip", ask.name));
      const keys = make("div", "answer-keys");
      const head = make("div", "answer-head");
      head.append(title, keys);
      this.root.append(head);
      if (ask.state === "working") {
        const waits = this.hooks.waits(ask.session);
        const state = waits ? say("Needs your answer") : say("Working…");
        title.append(make("span", `answer-state${waits ? " waits" : ""}`, `· ${state}`));
      } else if (ask.state === "failed") this.root.append(make("p", "answer-failure", ask.why));
      else if (ask.state === "answered") this.drawAnswer(ask, keys);
      if (ask.state !== "working")
        this.key(keys, ask.state === "failed" ? "primary" : "", say("Retry"), () =>
          this.hooks.again(ask.id),
        );
      const { open } = this.hooks;
      if (open) this.key(keys, "", say("Open chat"), () => open(ask.session, ask.name));
      if (ask.state === "working") this.key(keys, "", say("Cancel"), () => this.hooks.done(ask.id));
      else {
        const close = iconButton("tool", "close", say("Dismiss"));
        close.addEventListener("click", () => this.hooks.done(ask.id));
        keys.append(close);
      }
    }
    this.hooks.changed();
  }

  private key(keys: HTMLElement, look: string, name: string, run: () => void): HTMLButtonElement {
    const key = button(`word-key ${look}`.trim(), name);
    key.addEventListener("click", run);
    keys.append(key);
    return key;
  }

  private drawAnswer(ask: Extract<Asked, { state: "answered" }>, keys: HTMLElement): void {
    const { id, name, text, artwork, sketch } = ask;
    const drawn = this.drawn?.of === id ? this.drawn : undefined;
    const append = this.key(keys, "primary", say("Append below"), async () => {
      append.disabled = true;
      if (await this.hooks.append({ by: name, text, drawn })) this.hooks.done(id);
      append.disabled = false;
    });
    const waits = !!artwork && !drawn && this.lost !== id;
    append.disabled = waits || !(text || drawn);
    const replace = sketch && drawn?.sketch && this.hooks.replaces(sketch);
    if (replace && drawn.sketch) {
      const next = drawn.sketch;
      this.key(keys, "", say("Replace sketch"), () => {
        replace(next);
        this.hooks.done(id);
      });
    }
    const body = make("div", "answer-body");
    if (text) body.append(make("p", "answer-text", plainTextOf(text)));
    if (drawn?.data) {
      const picture = document.createElement("img");
      picture.alt = drawn.name;
      picture.src = `data:${pictureType(drawn.name)};base64,${drawn.data}`;
      body.append(picture);
    }
    this.root.append(body);
    if (artwork && waits) void this.load(id, artwork);
  }

  private async load(of: string, { id, name }: Artwork): Promise<void> {
    if (this.loading === of) return;
    this.loading = of;
    const data = await this.hooks.picture(id);
    if (this.loading === of) this.loading = "";
    if (data) {
      const source = isSketch(name) && new TextDecoder().decode(base64ToBytes(data));
      this.drawn = { of, name, data, sketch: source ? readSketch(source) : undefined };
    } else {
      this.lost = of;
      this.hooks.tell(say("Could not import {name}", { name }));
    }
    if (this.shown?.id === of) this.draw();
  }
}

export function pictureType(name: string): string {
  const kind = name.split(".").at(-1)?.toLowerCase();
  return `image/${kind === "svg" ? "svg+xml" : kind === "jpg" ? "jpeg" : kind}`;
}
