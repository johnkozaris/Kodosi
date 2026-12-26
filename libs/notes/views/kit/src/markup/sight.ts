import type { Mark, Place } from "@notes/contract";
import { make, mayMove } from "../dom";
import { WIDE } from "../ink/ink";
import { strokeBox } from "../ink/shapes";
import type { Ground } from "./ground";
import type { Picture, Shared } from "./shared";

/** What the app shows now, as a picture. */
export interface Seen {
  readonly place: Place;
  readonly picture: Picture;
}

/** The app, which makes pictures of what it shows. */
export interface Camera {
  see(): Promise<Seen | null | undefined>;
  /** The view of the page that begins at this line. There is none when the page is not the same any more. */
  part(line: number): Promise<Picture | null | undefined>;
}

/** A page of so many views goes to the others whole. */
const SHORT = 8;
/** So long the name of a person stands beside their stroke, and so long it takes to go. */
const NAMED = 2000;
const FADES = 400;

/** What the person has before them of the pictures under the marks. */
export class Sight {
  readonly root = make("div", "scroll");
  /** The line of the page at the top. */
  top = 0;
  /** Where the person was, while the page shows what they write about. */
  private home: number | undefined;
  private readonly camera: Camera;
  private readonly ground: Ground;
  private readonly shared: Shared;
  private readonly cleared: () => void;
  /** What this device showed. As long as the pictures are of it, more of them can come. */
  private seen: Place | undefined;
  private filling = false;
  /** Where others look at the page and miss a picture. */
  private readonly wishes = new Set<number>();
  /** The person moved the page or drew on it, so it does not follow the pens of others any more. */
  private steers = false;

  /** `cleared` runs once the name of a person is gone from the paper. */
  constructor(camera: Camera, ground: Ground, shared: Shared, cleared: () => void) {
    this.camera = camera;
    this.ground = ground;
    this.shared = shared;
    this.cleared = cleared;
    const { root } = this;
    root.tabIndex = -1;
    root.append(ground.root);
    root.addEventListener("scroll", () => this.moved(), { passive: true });
    const steer = () => {
      this.steers = true;
      this.home = undefined;
    };
    for (const sign of ["pointerdown", "wheel", "keydown"] as const)
      root.addEventListener(sign, steer, { passive: true });
  }

  /** The pictures are of what this device shows. */
  get isOwn(): boolean {
    return !!this.seen && this.ground.place === this.seen;
  }

  /** The line that the person went to. */
  get line(): number {
    return this.home ?? this.top;
  }

  /** Pixels of the screen in one pixel of the page. */
  private get zoom(): number {
    return this.ground.root.clientWidth / (this.ground.place?.width || 1);
  }

  /** Begins with what the app shows. Says whether there is something. */
  async see(): Promise<boolean> {
    const seen = await this.camera.see();
    // Somebody else can have been first meanwhile.
    if (this.ground.place) return true;
    if (!seen) return false;
    this.seen = seen.place;
    this.ground.begin(seen.place);
    const picture = await this.ground.fit(seen.picture);
    if (picture && this.isOwn) this.shared.lay(picture);
    return true;
  }

  /** Another picture is there, at the line that somebody saw first. */
  start(): void {
    this.wishes.clear();
    this.settle(this.ground.first);
    void this.fill();
  }

  /** The window has another size, and the page the same line at the top. What fits begins at its own. */
  settle(line = this.ground.scrolls ? this.line : 0): void {
    [this.top, this.home] = [line, undefined];
    this.root.scrollTop = line * this.zoom;
  }

  private moved(): void {
    this.top = this.root.scrollTop / this.zoom;
    this.ground.moved(this.top, this.shared.marks);
    void this.fill();
  }

  /** Somebody else looks at this line of the page. */
  bring(line: number): void {
    this.wishes.add(line);
    void this.fill();
  }

  /** Brings the views that come into sight, and those beside them. The page of somebody else brings its own. */
  async fill(): Promise<void> {
    if (this.filling) return;
    if (!this.isOwn) {
      const { missing, ground } = this;
      const { height = 1 } = ground.place ?? {};
      // Whoever scrolls passes many lines, and asks once for each view.
      this.shared.want(missing && Math.floor(missing / height) * height);
      return;
    }
    this.filling = true;
    for (let line = this.missing; this.isOwn && line !== undefined; line = this.missing) {
      const part = await this.camera.part(line);
      const picture = part && (await this.ground.fit(part));
      if (!this.isOwn) break;
      if (picture) this.shared.lay(picture);
      // The page of this device is another one now, or there is no room for more of it.
      if (!picture || this.missing === line) this.seen = undefined;
    }
    this.filling = false;
  }

  /** What no picture shows: first in sight or beside it, then where others look. For them a short page comes whole. */
  private get missing(): number | undefined {
    const { ground, root, top, wishes, zoom } = this;
    const { place } = ground;
    if (!place || !ground.count) return;
    const { height, whole } = place;
    const gap = (from: number, to: number) => ground.gap(Math.max(0, from), Math.min(whole, to));
    const near = gap(top - height / 2, top + root.clientHeight / zoom + height / 2);
    if (near !== undefined || !this.isOwn) return near;
    for (const line of wishes) {
      const wished = gap(line, line + height);
      if (wished !== undefined) return wished;
    }
    return this.shared.sheet && whole <= SHORT * height ? gap(0, whole) : undefined;
  }

  /** Shows whose pen it is. Whoever only looks on sees where it draws, above the last `below` pixels. */
  follow(mark: Mark, below: number): void {
    const place = this.placeOf(mark);
    if (place && mark.by) this.name(mark.by, place.right, place.bottom);
    if (!this.steers) this.reveal(mark, below, mayMove() ? "smooth" : "instant");
  }

  /** The person writes about this mark, so it stays above the last `below` pixels until there is more room. */
  keep(mark: Mark, below: number): void {
    const { line } = this;
    if (this.reveal(mark, below, "instant")) this.home = line;
  }

  /** Says whether the page had to move. */
  private reveal(mark: Mark, below: number, behavior: ScrollBehavior): boolean {
    const { ground, root } = this;
    const place = this.placeOf(mark);
    if (!place) return false;
    const from = ground.root.offsetTop;
    const [top, bottom, free] = [from + place.top, from + place.bottom, root.clientHeight - below];
    if (top >= root.scrollTop && bottom <= root.scrollTop + free) return false;
    root.scrollTo({ top: (top + bottom - free) / 2, behavior });
    return true;
  }

  /** Where a mark lies on the pictures, in pixels of the screen. */
  private placeOf(mark: Mark): { top: number; right: number; bottom: number } | undefined {
    const box = strokeBox(mark);
    const unit = this.ground.root.clientWidth / WIDE;
    return box && { top: box.top * unit, right: box.right * unit, bottom: box.bottom * unit };
  }

  /** The name of a person stands beside their last stroke for a moment. */
  private name(by: string, x: number, y: number): void {
    const { root } = this.ground;
    for (const other of root.querySelectorAll(".mate"))
      if (other.textContent === by) other.remove();
    const mate = make("span", "mate clip", by);
    root.append(mate);
    const wide = mate.offsetWidth;
    const left = Math.max(0, Math.min(x - wide / 2, root.clientWidth - wide));
    mate.style.translate = `${left}px ${y}px`;
    const fade = { delay: NAMED, duration: mayMove() ? FADES : 0 };
    mate.animate({ opacity: 0 }, fade).addEventListener("finish", () => {
      mate.remove();
      this.cleared();
    });
  }
}
