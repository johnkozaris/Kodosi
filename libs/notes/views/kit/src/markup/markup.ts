import type { FromSheet, Mark, Stroke, ToSheet } from "@notes/contract";
import { say } from "@notes/words";
import { AskLine } from "../agents/askline";
import { composingKey, keepCaret, make, toolButton } from "../dom";
import { watchFingers } from "../fingers";
import { Hand } from "../ink/hand";
import { Handover, type InkHost } from "../ink/handover";
import { strokeId, WIDE } from "../ink/ink";
import type { InHand } from "../ink/pens";
import { Ground } from "./ground";
import { MarkPad } from "./pad";
import { Shared } from "./shared";
import { type Camera, Sight } from "./sight";
import { picturesOf } from "./views";

/** What goes to the agent of the session. The strokes leave their sheet once it has them. */
export interface Question {
  /** What the person asks. The app knows what it is about. */
  readonly text: string;
  /** PNGs in base64. */
  readonly pictures: readonly string[];
  readonly strokes: readonly number[];
  readonly sheet: string | undefined;
  /** What the pictures show, if it was in the browser. */
  readonly address: string | undefined;
}

export interface MarkupHost extends Camera {
  /** The name of what is marked, for whoever hears the page. */
  readonly title: string;
  readonly agent: string;
  /** Somebody marked it before, so the pictures come with the sheet. */
  readonly marked: boolean;
  /** The person opened it. One that opens by itself leaves the keyboard where it is. */
  readonly asked: boolean;
  /** There is something to see, so all of this can lie over the canvas. */
  ready(): void;
  /** What stands in the bar now, to be kept until it is sent. */
  typed(words: string): void;
  /** Says whether the agent has it. */
  ask(question: Question): Promise<boolean>;
  /**
   * The person is done here. The page of this device goes on at this line. `drawn` says that marks are left, and
   * `waits` that a stroke is on this device alone. Once that is heard, this comes again.
   */
  close(line: number | undefined, drawn: boolean, waits: boolean): void;
  readonly ink?: InkHost | undefined;
}

const PEN = 4;
const ERASER = 14;

/** Something that a canvas shows, held still, so that everybody who has it there can draw on it with a red pen. */
export class Markup {
  readonly pen: Handover | undefined;

  private readonly host: MarkupHost;
  private readonly ground = new Ground(() => this.shown());
  private readonly shared: Shared;
  private readonly sight: Sight;
  private readonly pad: MarkPad;
  private readonly hand: Hand;
  private readonly foot = make("div", "foot");
  private readonly line: AskLine;
  private readonly undoKey = toolButton("tool", "undo", say("Undo"));
  private readonly clearKey = toolButton("tool", "trash", say("Take everything off"));
  private readonly touch = matchMedia("(pointer: coarse)");
  /** The person's own strokes that went off, for a second thought. */
  private undone: Mark[] = [];
  /** It was put away before its last stroke was heard. */
  private leaves = false;

  constructor(host: MarkupHost, post: (message: ToSheet) => void) {
    this.host = host;
    const { ground, foot, undoKey, clearKey } = this;
    this.shared = new Shared(ground, {
      say: post,
      changed: () => this.draw(),
      drawn: (mark) => this.sight.follow(mark, foot.offsetHeight),
      wanted: (line) => this.sight.bring(line),
      over: () => this.finish(),
    });
    this.sight = new Sight(host, ground, this.shared, () => this.pen?.refresh());
    this.pad = new MarkPad(ground.root, (add, off) => {
      this.undone = [];
      this.change(add, off);
    });
    const inHand = () => this.inHand;
    this.hand = new Hand(this.pad, { inHand });

    const dock = make("section", "dock");
    this.line = new AskLine(dock, {
      hint: () => say("Ask {name}", { name: host.agent }),
      ready: (typed) => typed || this.shared.marks.length > 0,
      send: (text) => this.send(text),
      sent: () => {
        host.typed(this.line.words.value);
        this.finish();
      },
      changed: () => this.pen?.update(),
    });
    const bar = make("div", "dock-bar");
    bar.append(undoKey, clearKey, make("span", "sep"), this.line.words, this.line.key);
    const card = make("div", "dock-card float");
    card.append(bar);
    dock.append(card);
    foot.append(dock);

    this.build();
    const { hand, pad, sight } = this;
    const parts = { pad, hand, inHand, scroll: sight.root, apart: () => foot.children };
    this.pen = host.ink && new Handover(host.ink, parts);
    this.useFinger(!host.ink?.penFirst);
    this.draw();
    if (!host.marked) void this.see();
  }

  /** The line to the sheet is there, for the first time or again. */
  attach(): void {
    this.shared.attach();
  }

  take(message: FromSheet): void {
    const { marks } = this.shared;
    this.shared.take(message);
    if (this.shared.marks !== marks) this.pen?.refresh();
    // The marks that the app knew of are off again, before this device saw them.
    const gone = message.type === "sheet" && !message.sheet;
    if (!gone || !this.host.marked || this.ground.place) void this.sight.fill();
    else if (this.host.asked) void this.see();
    else this.dismiss();
    if (this.leaves && !this.shared.waits) this.dismiss();
  }

  /** Brings back what the person wrote before and did not send. */
  write(words: string): void {
    this.line.write(words);
  }

  show(): void {
    this.leaves = false;
    document.documentElement.dataset.shown = "";
    this.pen?.resume();
  }

  hide(): void {
    this.cancelPen();
    delete document.documentElement.dataset.shown;
    this.pen?.resume();
  }

  /** The window or the letters have another size. */
  onResize(): void {
    const { ground, line, sight } = this;
    if (!line.hasKeyboard) ground.hold(false);
    sight.settle();
    line.fit();
    this.keepLast();
  }

  /** The keyboard of a phone takes half of the page. */
  private keepLast(): void {
    const { foot, last, line, sight } = this;
    if (line.hasKeyboard && last) sight.keep(last, foot.offsetHeight);
  }

  /** Puts it away, for this device only. */
  dismiss(): void {
    this.cancelPen();
    const { sight, shared } = this;
    this.leaves = shared.waits;
    this.host.close(sight.isOwn ? sight.line : undefined, shared.marks.length > 0, shared.waits);
  }

  /** What stood on the sheet is gone. A stroke that is under way begins a new one. */
  private finish(): void {
    if (!this.hand.busy) this.dismiss();
  }

  cancelPen(): void {
    this.hand.penCancel();
  }

  private async see(): Promise<void> {
    if (!(await this.sight.see())) this.dismiss();
  }

  private shown(): void {
    // What went off was on another picture.
    this.undone = [];
    this.sight.start();
    this.draw();
    // Whoever comes to the marks of others sees at once whose they are.
    const last = this.shared.marks.findLast((mark) => mark.by);
    if (last) this.sight.follow(last, this.foot.offsetHeight);
    if (this.host.asked && !this.touch.matches) this.line.focus();
    this.host.ready();
  }

  private build(): void {
    const { foot, ground, host, sight } = this;
    const root = make("main", "markup");
    root.setAttribute("aria-label", host.title);
    document.title = host.title;
    root.append(sight.root, foot);
    document.documentElement.dataset.markup = "";
    document.body.append(root);

    this.undoKey.addEventListener("click", () => this.undo());
    this.clearKey.addEventListener("click", () => this.takeOff(this.shared.marks));
    document.addEventListener("keydown", (event) => this.key(event));
    this.line.words.addEventListener("input", () => host.typed(this.line.words.value));
    this.line.words.addEventListener("focus", () => ground.hold(this.touch.matches));
    root.addEventListener("contextmenu", (event) => {
      if (event.target !== this.line.words) event.preventDefault();
    });
    keepCaret(foot);
    new ResizeObserver(() => this.onResize()).observe(root);
    new ResizeObserver(() => {
      root.style.setProperty("--foot", `${foot.offsetHeight}px`);
      this.keepLast();
    }).observe(foot);
    // What the pen draws began on a picture of another size, or on another one.
    new ResizeObserver(() => this.cancelPen()).observe(ground.root);

    this.hand.watch(sight.root);
    sight.root.addEventListener("pointerdown", ({ pointerType }) => {
      // The keys move the page then, as they did before.
      sight.root.focus({ preventScroll: true });
      // A hand rests beside a pen, so from then on a finger moves the page.
      if (pointerType === "pen" && this.touch.matches) this.useFinger(false);
    });
    watchFingers(sight.root, {
      draws: () => this.hand.drawWithPointer,
      joined: () => this.cancelPen(),
      tapped: (fingers) => {
        if (fingers === 2) this.undo();
        else if (fingers === 3) this.redo();
      },
    });
  }

  private key(event: KeyboardEvent): void {
    if (composingKey(event)) return;
    const { words } = this.line;
    const command = event.metaKey || event.ctrlKey;
    if (event.key === "Escape") this.dismiss();
    else if (event.target === words) return;
    else if (command && event.key.toLowerCase() === "z") {
      if (event.shiftKey) this.redo();
      else this.undo();
    } else {
      // Whoever begins to type means the words.
      if (event.key.trim().length === 1 && !command && !event.altKey) this.line.focus();
      return;
    }
    event.preventDefault();
  }

  private useFinger(on: boolean): void {
    this.hand.drawWithPointer = on;
    document.documentElement.toggleAttribute("data-draw", on);
  }

  /** One red pen. Its width lies between what fits this screen and what fits the page, so it is right for others too. */
  private get inHand(): InHand {
    const unit = WIDE / (this.ground.root.clientWidth || WIDE);
    const width = Math.max(1, Math.round(PEN * Math.sqrt(unit)));
    const eraserRadius = ERASER * unit;
    return { mode: "fineliner", nib: { width, color: "red" }, shape: "line", eraserRadius };
  }

  private draw(): void {
    const { marks } = this.shared;
    this.ground.moved(this.sight.top, marks);
    this.pad.show(marks, this.ground.view.whole);
    this.undoKey.disabled = !this.last;
    this.clearKey.disabled = !marks.length;
    this.line.refresh();
  }

  private get last(): Mark | undefined {
    return this.shared.marks.findLast((mark) => !mark.by);
  }

  private change(add: readonly Stroke[], off: readonly Mark[]): void {
    this.undone.push(...off.filter(({ by }) => !by));
    this.shared.change(
      add,
      off.map(({ id }) => id),
    );
  }

  private takeOff(marks: readonly Mark[]): void {
    this.change([], marks);
    this.pen?.refresh();
  }

  /** Takes off the stroke that this person drew last. */
  private undo(): void {
    if (this.last) this.takeOff([this.last]);
  }

  private redo(): void {
    const stroke = this.undone.pop();
    if (!stroke) return;
    // The number that it had is off for good.
    this.change([{ ...stroke, id: strokeId() }], []);
    this.pen?.refresh();
  }

  private async send(text: string): Promise<boolean> {
    const { ground, pad, shared, sight } = this;
    const { marks, sheet } = shared;
    const line = (sight.top * WIDE) / (ground.place?.width || 1);
    const pictures = await picturesOf(ground, pad, marks, line);
    const shows = ground.place?.shows;
    const address = shows && "address" in shows ? shows.address : undefined;
    const strokes = marks.map(({ id }) => id);
    return this.host.ask({ text, pictures, strokes, sheet, address });
  }
}
