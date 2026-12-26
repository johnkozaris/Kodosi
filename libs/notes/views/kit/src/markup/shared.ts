import {
  type FromSheet,
  type Mark,
  type Place,
  type Sheet,
  type Still,
  type Stroke,
  type ToSheet,
} from "@notes/contract";

export type Picture = Omit<Still, "sheet" | "index">;

/** What the strokes are on. */
export interface Pictures {
  readonly place: Place | undefined;
  readonly count: number;
  at(index: number): Picture;
  /** Somebody else drew first, so the pictures are theirs. */
  begin(place: Place): void;
  lay(picture: Picture): void;
}

interface Hooks {
  say(message: ToSheet): void;
  changed(): void;
  /** Somebody drew this, or this person on another device. */
  drawn(mark: Mark): void;
  /** Somebody else looks at this line, and no picture shows it. */
  wanted(line: number): void;
  /** Nobody draws here any more. */
  over(): void;
}

function same(one: Place, other: Place | undefined): boolean {
  const picture = (place?: Place) => JSON.stringify([place?.shows, place?.width, place?.whole]);
  return picture(one) === picture(other);
}

/**
 * The marks that this device shows: the sheet as it last heard it, and what was said here and not heard back.
 * The computer of the session has the sheet. It answers everything, also what it knew already, and says it to
 * everybody in the same order.
 */
export class Shared {
  /** The later ones lie over the earlier ones. */
  marks: Mark[] = [];
  /** The sheet that they are on, once there is one. */
  sheet: string | undefined;

  private readonly pictures: Pictures;
  private readonly hooks: Hooks;
  /** This device began the sheet, so it makes the pictures. */
  private mine = false;
  private heard: readonly Mark[] = [];
  /** What was said and not heard back: strokes that go on, and nothing for each one that goes off. */
  private readonly waiting = new Map<number, Stroke | undefined>();
  /** The sheet answered over this line. Before that nobody knows what to say. */
  private answered = false;
  /** The line that the others were asked for last. */
  private asked: number | undefined;

  constructor(pictures: Pictures, hooks: Hooks) {
    this.pictures = pictures;
    this.hooks = hooks;
  }

  /** Something is on this device alone. */
  get waits(): boolean {
    return this.waiting.size > 0;
  }

  /** The line to the sheet is there, for the first time or again. */
  attach(): void {
    [this.answered, this.asked] = [false, undefined];
    const { sheet } = this;
    this.hooks.say({ type: "look", ...(sheet && { sheet }), stills: this.pictures.count });
  }

  take(said: FromSheet): void {
    if (said.type === "still") {
      if (said.sheet === this.sheet && said.index === this.pictures.count) this.pictures.lay(said);
    } else if (said.type === "want") {
      if (said.sheet === this.sheet && this.mine) this.hooks.wanted(said.line);
    } else if (said.type === "changed") {
      if (said.sheet === this.sheet) this.hear(said.add, said.drop);
    } else {
      const first = !this.answered;
      this.answered = true;
      if (said.sheet) this.adopt(said.sheet, first);
      else this.end();
    }
  }

  /** The person drew this, or took it off. */
  change(add: readonly Stroke[], drop: readonly number[]): void {
    for (const stroke of add) this.waiting.set(stroke.id, stroke);
    for (const id of drop) {
      // Nobody heard of a stroke before there was a sheet.
      if (this.sheet) this.waiting.set(id, undefined);
      else this.waiting.delete(id);
    }
    if (this.sheet) this.say(add, drop);
    else this.begin();
    this.show();
  }

  /** One more view of the page, from this device. */
  lay(picture: Picture): void {
    this.pictures.lay(picture);
    if (this.mine && this.answered) this.tell(this.pictures.count - 1);
  }

  /** The person looks at a line that no picture shows, or at none any more. */
  want(line: number | undefined): void {
    const { sheet } = this;
    if (!sheet || !this.answered || line === this.asked) return;
    this.asked = line;
    if (line !== undefined) this.hooks.say({ type: "want", sheet, line });
  }

  private say(add: readonly Stroke[], drop: readonly number[]): void {
    const { sheet } = this;
    if (!sheet || !this.answered || !(add.length || drop.length)) return;
    this.hooks.say({ type: "change", sheet, add: [...add], drop: [...drop] });
  }

  private begin(): void {
    const { pictures } = this;
    const add = this.added;
    if (!this.answered || !add.length || !pictures.place) return;
    [this.sheet, this.mine] = [crypto.randomUUID(), true];
    const still = { ...pictures.at(0), sheet: this.sheet, index: 0 };
    this.hooks.say({ type: "begin", place: pictures.place, still, add });
    this.tell(1);
  }

  /** Tells the pictures from this one on. */
  private tell(from: number): void {
    const { pictures, sheet } = this;
    for (let index = from; index < pictures.count && sheet; index++)
      this.hooks.say({ type: "still", ...pictures.at(index), sheet, index });
  }

  /** `first` is what a line begins with. Nobody knows what of the words before it arrived. */
  private adopt({ id, place, stills, marks }: Sheet, first: boolean): void {
    const other = id !== this.sheet;
    if (other) {
      // What was drawn on another picture means nothing on this one. A browser looks different each time.
      const again = this.sheet && "address" in place.shows;
      if (again || !same(place, this.pictures.place)) this.waiting.clear();
      [this.sheet, this.mine, this.asked] = [id, false, undefined];
      this.pictures.begin(place);
    }
    // A mark that is drawn already stays the same one, so nothing is drawn again after a lost connection.
    const drawn = new Map(this.marks.map((mark) => [mark.id, mark]));
    this.heard = marks.map((mark) => drawn.get(mark.id) ?? mark);
    const there = new Set(marks.map((mark) => mark.id));
    for (const [stroke, on] of this.waiting) {
      if (there.has(stroke) === !!on) this.waiting.delete(stroke);
    }
    this.show();
    if (!first && !other) return;
    const drop = [...this.waiting.keys()].filter((stroke) => there.has(stroke));
    this.say(this.added, drop);
    if (this.mine) this.tell(stills);
  }

  /** Nothing is left on the sheet. What was drawn here since then begins a new one. */
  private end(): void {
    const { sheet } = this;
    // Whoever took off the last stroke goes on with the same picture.
    const here = !sheet || this.waits;
    [this.sheet, this.mine, this.heard] = [undefined, false, []];
    for (const [stroke, on] of this.waiting) if (!on) this.waiting.delete(stroke);
    this.show();
    this.begin();
    if (!here) this.hooks.over();
  }

  private hear(add: readonly Mark[], drop: readonly number[]): void {
    const off = new Set(drop);
    for (const stroke of off) this.waiting.delete(stroke);
    const heard = this.heard.filter((mark) => !off.has(mark.id));
    const there = new Set(heard.map((mark) => mark.id));
    const elsewhere = add.filter((mark) => !there.has(mark.id) && !this.waiting.has(mark.id));
    for (const mark of add) {
      const own = this.waiting.get(mark.id);
      if (own) this.waiting.delete(mark.id);
      if (!there.has(mark.id)) heard.push(own ?? mark);
    }
    this.heard = heard;
    this.show();
    for (const mark of elsewhere) this.hooks.drawn(mark);
  }

  private get added(): Stroke[] {
    return [...this.waiting.values()].filter((stroke) => stroke !== undefined);
  }

  private show(): void {
    const on = this.waits ? this.heard.filter((mark) => !this.waiting.has(mark.id)) : this.heard;
    const marks = [...on, ...this.added];
    if (marks.length === this.marks.length && marks.every((mark, at) => mark === this.marks[at]))
      return;
    this.marks = marks;
    this.hooks.changed();
  }
}
