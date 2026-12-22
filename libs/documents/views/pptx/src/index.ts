import { Bar, composingKey, keyOf, rule, undoKey } from "@documents/bar";
import {
  type Area,
  areaOf,
  type Client,
  type Editor,
  followLink,
  type Group,
  Outbox,
  type Person,
  type Pictures,
  partsOf,
  type Sent,
  Status,
  settled,
} from "@documents/client";
import type { Changed, Peer } from "@documents/contract";
import { say } from "@documents/words";
import { Plus, TextCursorInput, Trash } from "lucide";
import { Node as ProseNode } from "prosemirror-model";
import {
  assetsOf,
  type Change,
  Deck,
  type Fields,
  Fitting,
  newId,
  type Shape,
  type Slide,
  type Snapshot,
  touches,
} from "./deck";
import { SlideList } from "./list";
import { type Scene, Stage } from "./stage";
import { type Link, schema } from "./text";
import { Texts } from "./texts";
import { Writing } from "./writing";
import "./pptx.css";

const TEXT_BOX = { x: 1_000_000, y: 1_000_000, width: 3_000_000, height: 900_000 };

class PptxEditor implements Editor, Pictures, Scene {
  readonly status: Status;
  /** The host could not keep a shape as this page sent it. */
  needsSnapshot = false;
  deck: Deck | undefined;
  selected: string | null = null;
  people: readonly Peer[] = [];
  canEdit = false;
  private readonly client: Client;
  private readonly bar: Bar;
  private readonly undoKey = undoKey(() => this.undoLast());
  private readonly list: SlideList;
  private readonly stage: Stage;
  private readonly texts = new Texts((link) => this.follow(link));
  private readonly outbox = new Outbox<Change>();
  private undoes: Change[] = [];
  private current = "";
  private writing: Writing | undefined;

  constructor(root: HTMLElement, client: Client) {
    this.client = client;
    this.status = new Status(root);
    this.bar = new Bar(say("Slides"), this.status);
    this.list = new SlideList(
      (slide) => this.open(slide),
      (slide, index) => this.moveSlide(slide, index),
    );
    this.stage = new Stage(this, client, () => this.placeWriting());
    this.stage.element.addEventListener("keydown", (event) => this.key(event));
    const body = document.createElement("div");
    body.className = "slides-body";
    body.append(this.list.element, this.stage.element);
    root.append(this.bar.element, body);
  }

  get slide(): Slide | undefined {
    return this.deck?.slide(this.current);
  }

  get writes(): string | null {
    return this.writing?.shape ?? null;
  }

  wordsOf(shape: Shape): ProseNode {
    const text = this.texts.of(this.current, shape.id);
    return text?.state.doc ?? ProseNode.fromJSON(schema, shape.text);
  }

  private showBar(): void {
    const key = (label: string, icon: typeof Plus, press: () => void) =>
      keyOf({ label, icon, press });
    const keys = [
      this.undoKey,
      rule(),
      key(say("New slide"), Plus, () => this.addSlide()),
      key(say("Text box"), TextCursorInput, () => this.addTextBox()),
      key(say("Delete"), Trash, () => this.removeSelected()),
    ];
    this.bar.show(this.canEdit ? keys : null, () =>
      this.undoKey.show({ enabled: this.undoes.length > 0 }),
    );
  }

  private key(event: KeyboardEvent): void {
    if (!this.canEdit || this.writing || composingKey(event)) return;
    if ((event.metaKey || event.ctrlKey) && event.key === "z") this.undoLast();
    else if (event.key === "Delete" || event.key === "Backspace") this.removeSelected();
    else return;
    event.preventDefault();
  }

  load(raw: unknown, person: Person, sent: Sent): void {
    const deck = new Deck(raw as Snapshot);
    const dropped = this.outbox.loaded(sent);
    const fitting = new Fitting(deck.slides);
    this.outbox.move((change) => fitting.fit(change));
    for (const change of this.outbox.unanswered()) deck.change(change);
    const lost = this.texts.reopen(deck, sent);
    if (lost || dropped || fitting.lost) this.status.kept(lost);
    this.stopWriting();
    this.deck = deck;
    this.canEdit = person.canEdit;
    this.needsSnapshot = false;
    this.undoes = [];
    this.selected = null;
    if (!this.slide) this.current = deck.slides[0]?.id ?? "";
    this.client.retainAssets(assetsOf(deck.slides));
    this.showBar();
    this.drawList();
    this.stage.letGo();
    this.stage.draw();
  }

  apply(changed: Changed, own: boolean): void {
    const changes = partsOf(changed.body as Change | Group<Change>);
    const before = this.current;
    if (own) this.outbox.answered();
    for (const change of changes) {
      if (change.kind === "text") this.receive(change, changed.client, own);
      else if (!own) this.showForeign(change);
      else if (change.kind === "addShape") {
        const shape = this.deck?.shape(change.slide, change.shape.id);
        if (shape && shape.source !== change.shape.source) this.needsSnapshot = true;
      }
    }
    if (own) return;
    if (changes.some((change) => change.kind.endsWith("Slide"))) this.drawList();
    if (this.current !== before) this.client.place({ slide: this.current });
    if (this.current !== before || changes.some((change) => touches(change, this.current))) {
      this.draw();
    }
  }

  private receive(
    { slide, shape, steps }: Extract<Change, { kind: "text" }>,
    client: string,
    own: boolean,
  ): void {
    const text = this.texts.of(slide, shape);
    if (!text) return;
    const state = text.apply(text.received(steps, client, own));
    if (this.writing?.text === text) this.writing.show(state);
  }

  /** Shows what someone else did, except where a change from here is on its way. */
  private showForeign(change: Change): void {
    const waiting = this.outbox.unanswered();
    if (change.kind === "shape") {
      const own = waiting.flatMap((known) =>
        known.kind === "shape" && touches(known, change.slide, change.shape)
          ? Object.keys(known.fields)
          : [],
      );
      const fields = Object.entries(change.fields).filter(([name]) => !own.includes(name));
      this.show({ ...change, fields: Object.fromEntries(fields) });
      return;
    }
    if (change.kind === "removeSlide" || change.kind === "removeShape") {
      const shape = change.kind === "removeShape" ? change.shape : undefined;
      const gone = (known: Change) => touches(known, change.slide, shape);
      this.outbox.move((known) => (gone(known) ? null : known));
      this.undoes = this.undoes.filter((known) => !gone(known));
    }
    this.show(change);
  }

  /** Puts a change in the deck, and lets go of everything that it took away. */
  private show(change: Change): void {
    const deck = this.deck;
    if (!deck) return;
    deck.change(change);
    this.texts.follow(deck);
    if (!this.slide) {
      this.current = deck.slides[0]?.id ?? "";
      this.selected = null;
      this.stage.letGo();
    }
    if (this.selected && !deck.shape(this.current, this.selected)) {
      this.selected = null;
      this.stage.letGo();
    }
    const { writing } = this;
    if (writing && !deck.shape(writing.slide, writing.shape)) this.stopWriting();
  }

  /** Makes a change here and sends it. */
  private change(change: Change): void {
    this.show(change);
    this.outbox.add(change);
    this.client.pull();
  }

  batch(): unknown | null {
    return this.outbox.batch(this.texts.waiting());
  }

  private draw(): void {
    this.bar.update();
    this.stage.draw();
    this.placeWriting();
  }

  private drawList(): void {
    this.list.draw(this.deck?.slides ?? [], this.current, this.people, this.canEdit);
  }

  private open(slide: string): void {
    this.stopWriting();
    this.current = slide;
    this.selected = null;
    this.client.place({ slide });
    this.list.choose(slide);
    this.stage.letGo();
    this.draw();
  }

  select(shape: string | null): void {
    this.selected = shape;
    this.stage.element.focus({ preventScroll: true });
    this.stage.choose();
    this.client.place(shape ? { slide: this.current, shape } : { slide: this.current });
  }

  moved(shape: Shape, fields: Fields): void {
    if (this.canEdit && this.slide?.shapes.includes(shape)) {
      const { x, y, width, height, rotation } = shape;
      const at = { kind: "shape", slide: this.current, shape: shape.id } as const;
      this.undoes.push({ ...at, fields: { x, y, width, height, rotation } });
      this.change({ ...at, fields });
    }
    this.draw();
  }

  follow(link: Link): void {
    if (link.href) {
      followLink(link.href);
      return;
    }
    const slides = this.deck?.slides ?? [];
    const index = slides.findIndex((slide) => slide.id === this.current);
    const steps: Record<string, number> = {
      nextslide: index + 1,
      previousslide: index - 1,
      firstslide: 0,
      lastslide: slides.length - 1,
    };
    const target = link.slide ? this.deck?.slide(link.slide) : slides[steps[link.jump ?? ""] ?? -1];
    if (target) this.open(target.id);
  }

  write(shape: Shape): void {
    const text = this.texts.of(this.current, shape.id);
    if (!text || this.writing) return;
    const writing = new Writing(this.stage.element, this.current, shape.id, text, {
      canEdit: () => this.canEdit,
      typed: () => this.client.pull(),
      left: () => {
        if (this.writing !== writing) return;
        this.stopWriting();
        this.draw();
      },
    });
    this.select(shape.id);
    this.writing = writing;
    this.draw();
    writing.focus();
  }

  private placeWriting(): void {
    const { writing, deck } = this;
    const shape = writing && deck?.shape(writing.slide, writing.shape);
    if (!deck || !shape) return;
    const { scale, ...corner } = this.stage.corner();
    writing.place(shape, deck.theme, corner, scale);
  }

  private stopWriting(): void {
    const { writing } = this;
    this.writing = undefined;
    writing?.close();
  }

  private addTextBox(): void {
    const slide = this.slide;
    if (!slide) return;
    const shape: Shape = {
      id: newId(slide.shapes),
      name: "Text box",
      kind: "shape",
      placeholder: null,
      ...TEXT_BOX,
      rotation: 0,
      geometry: "rect",
      fill: null,
      line: null,
      asset: null,
      text: { type: "doc", content: [{ type: "paragraph" }] },
      look: null,
      link: null,
      order: slide.shapes.length,
      source: null,
    };
    this.undoes.push({ kind: "removeShape", slide: slide.id, shape: shape.id });
    this.change({ kind: "addShape", slide: slide.id, shape });
    this.draw();
    this.write(shape);
  }

  private addSlide(): void {
    const deck = this.deck;
    if (!deck) return;
    const index = deck.slides.findIndex((slide) => slide.id === this.current);
    const slide = newId(deck.slides);
    this.change({ kind: "addSlide", slide, position: deck.positionAt(index + 1) });
    this.drawList();
    this.open(slide);
  }

  private moveSlide(slide: string, index: number): void {
    this.change({ kind: "moveSlide", slide, position: this.deck?.positionAt(index) ?? 0 });
    this.drawList();
  }

  private removeSelected(): void {
    const { slide, selected } = this;
    if (!slide) return;
    if (selected) {
      const shape = slide.shapes.find(({ id }) => id === selected);
      if (shape) {
        const text = this.texts.of(slide.id, selected)?.state.doc.toJSON() ?? shape.text;
        this.undoes.push({ kind: "addShape", slide: slide.id, shape: { ...shape, text } });
      }
      this.change({ kind: "removeShape", slide: slide.id, shape: selected });
      this.draw();
    } else if ((this.deck?.slides.length ?? 0) > 1) {
      this.change({ kind: "removeSlide", slide: slide.id });
      this.drawList();
      this.open(this.current);
    }
  }

  private undoLast(): void {
    const change = this.undoes.pop();
    if (!change) return;
    this.change(change);
    this.draw();
  }

  peers(people: readonly Peer[]): void {
    this.people = people;
    this.list.showPeople(people);
    this.stage.showPeople();
  }

  closed(): void {
    this.canEdit = false;
    this.stopWriting();
    this.stage.letGo();
    this.drawList();
    this.draw();
    this.showBar();
  }

  async pictures(): Promise<number> {
    return this.deck?.slides.length ?? 0;
  }

  async picture(index: number): Promise<Area> {
    const slide = this.deck?.slides[index];
    if (!slide) throw new Error(`There is no slide ${index + 1}.`);
    this.open(slide.id);
    await this.stage.ready();
    await settled();
    return areaOf(this.stage.drawn());
  }

  selection(): string {
    const state = this.writing?.text.state;
    return state?.doc.textBetween(state.selection.from, state.selection.to, "\n") ?? "";
  }
}

export function createEditor(element: HTMLElement, client: Client): PptxEditor {
  return new PptxEditor(element, client);
}
