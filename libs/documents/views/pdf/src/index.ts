import {
  Bar,
  type Fitting,
  type Key,
  keyOf,
  rule,
  type Toggles,
  wellOf,
  Zoom,
} from "@documents/bar";
import {
  type Area,
  areaOf,
  type Client,
  type Editor,
  element,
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
import { ArrowDown, ArrowUp, Eraser, RotateCw, StickyNote, Trash } from "lucide";
import { PDFWorker } from "pdfjs-dist/legacy/build/pdf.mjs";
import {
  type Change,
  changeFile,
  meets,
  type Note,
  type Place,
  type Rect,
  type Snapshot,
  wordsOf,
} from "./file";
import { type Desk, drawFields, drawLayer, drawNotes, drawPeople, type Point } from "./layer";
import { ACTUAL, type Annotation, Pages, sizeOf } from "./pages";
import { type Tool, Tools } from "./tools";
import "./pdf.css";

const SPACE = 12;
const REDRAW_MS = 150;
const NOTE_POINTS = 24;
const RIGHT_ANGLE = 90;
const NOTE_COLOR = "FFD400";

class PdfEditor implements Editor, Pictures, Desk {
  readonly status: Status;
  people: readonly Peer[] = [];
  canEdit = false;
  private readonly client: Client;
  private readonly area = element("div", "document-page pdf-pages");
  private readonly bar: Bar;
  private readonly zoom: Zoom;
  private readonly tools: Tools;
  private readonly toolKeys: Toggles;
  private readonly pageKeys: readonly Key[];
  private readonly outbox = new Outbox<Change>();
  private readonly worker = PDFWorker.create({
    port: new Worker(new URL("./worker.ts", import.meta.url), { type: "module" }),
  });
  private file: Snapshot = { asset: "", pages: [], attached: false, notes: {}, fields: {} };
  private pages: Pages | undefined;
  private scale = 1;
  private resting = 0;
  /** The page that the keys of the bar change. */
  private page: string | undefined;
  private here: Place = {};

  constructor(root: HTMLElement, client: Client) {
    this.client = client;
    this.status = new Status(root);
    this.area.style.setProperty("--space", `${SPACE}px`);
    this.area.addEventListener("scroll", () => this.scrolled(), { passive: true });
    this.zoom = new Zoom({
      area: this.area,
      inset: 0,
      fits: () => this.fits(),
      scale: (scale) => this.zoomTo(scale),
    });
    this.tools = new Tools(this.area, {
      sheetOf: (page) => this.pages?.sheets.get(page),
      pressed: (page) => {
        this.page = page;
        this.placeAt({ page });
        this.bar.update();
      },
      picked: () => this.showKeys(),
      note: (page, at) => this.addNote(page, at),
      redact: (page, rect) => {
        this.change({ kind: "work", work: { kind: "redact", page, rects: [rect] } });
      },
    });
    const tool = (tool: Tool) => () => this.tools.pick(this.tools.picked === tool ? "read" : tool);
    this.toolKeys = wellOf(say("Tools"), [
      { label: say("Note"), icon: StickyNote, press: tool("note") },
      { label: say("Redact"), icon: Eraser, press: tool("redact") },
    ]);
    this.pageKeys = [
      keyOf({ label: say("Rotate"), icon: RotateCw, press: () => this.rotatePage() }),
      keyOf({ label: say("Move up"), icon: ArrowUp, press: () => this.movePage(-1) }),
      keyOf({ label: say("Move down"), icon: ArrowDown, press: () => this.movePage(1) }),
      keyOf({ label: say("Remove page"), icon: Trash, press: () => this.removePage() }),
    ];
    this.bar = new Bar(say("Pages"), this.zoom, this.status);
    root.append(this.bar.element, this.area);
  }

  private fits(): Record<Fitting, number> {
    const sizes = this.file.pages.map(sizeOf);
    const width = Math.max(0, ...sizes.map(([width]) => width));
    const height = Math.max(0, ...sizes.map(([, height]) => height));
    const across = (this.area.clientWidth - 1) / (width * ACTUAL + 2 * SPACE);
    const down = (this.area.clientHeight - 1) / (height * ACTUAL + 2 * SPACE);
    return { width: across, page: Math.min(across, down) };
  }

  private zoomTo(scale: number): void {
    this.scale = scale;
    this.area.style.setProperty("--zoom", String(scale));
    this.pages?.zoomTo(scale);
    clearTimeout(this.resting);
    this.resting = window.setTimeout(() => this.pages?.zoomed(), REDRAW_MS);
  }

  private scrolled(): void {
    this.placeInView();
    this.pages?.scrolled();
  }

  private placeAt(place: Place): void {
    if (this.here.page === place.page && this.here.note === place.note) return;
    this.here = place;
    this.client.place(place);
  }

  private placeInView(): void {
    const page = this.pages?.middle();
    if (page && page !== this.here.page) this.placeAt({ page });
  }

  private showBar(): void {
    const keys = [this.toolKeys, rule(), ...this.pageKeys];
    this.bar.show(this.canEdit ? keys : null, () => this.showKeys());
  }

  private showKeys(): void {
    const tool = this.tools.picked;
    this.toolKeys.show([{ active: tool === "note" }, { active: tool === "redact" }]);
    const { pages } = this.file;
    const index = pages.findIndex((page) => page.id === this.page);
    const enabled = [index >= 0, index > 0, index >= 0 && index + 1 < pages.length];
    enabled.push(index >= 0 && pages.length > 1);
    for (const [at, key] of this.pageKeys.entries()) key.show({ enabled: enabled[at] ?? false });
    const warns = tool === "redact" && this.file.attached;
    this.status.tell(warns ? say("Redacting also removes the files attached to this PDF.") : "");
  }

  private rotatePage(): void {
    const page = this.page;
    if (page) {
      this.change({ kind: "work", work: { kind: "rotate", page, degrees: RIGHT_ANGLE } });
    }
  }

  private removePage(): void {
    if (this.page) this.change({ kind: "work", work: { kind: "remove", page: this.page } });
  }

  private movePage(step: number): void {
    const pages = this.file.pages.map((page) => page.id);
    const from = this.page ? pages.indexOf(this.page) : -1;
    const to = from + step;
    if (from < 0 || to < 0 || to >= pages.length) return;
    pages.splice(to, 0, ...pages.splice(from, 1));
    this.change({ kind: "work", work: { kind: "order", pages } });
  }

  load(raw: unknown, person: Person, sent: Sent): void {
    const file = raw as Snapshot;
    const waiting = this.outbox.unanswered();
    const dropped = this.outbox.loaded(sent);
    const rest = this.outbox.unanswered();
    const lost = dropped ? waiting.filter((change) => !rest.includes(change)) : [];
    // What was written on another version of the file may mean another place in this one.
    if (this.pages && this.file.asset !== file.asset) {
      lost.push(...rest);
      this.outbox.clear();
    }
    if (lost.length > 0) this.status.kept(wordsOf(lost));
    this.file = file;
    this.canEdit = person.canEdit;
    if (!this.canEdit) this.tools.pick("read");
    this.open();
    this.showBar();
  }

  /** Shows the pages of the file as it is now. Old words and pixels go at once, also when a redaction loads slowly. */
  private open(): void {
    const { asset, pages } = this.file;
    this.client.retainAssets(new Set([asset]));
    const closed = this.pages?.close();
    const bytes = Promise.all([this.client.asset(asset), closed]).then(([bytes]) => bytes);
    this.pages = new Pages(this.area, pages, this.scale, bytes, this.worker, (sheet) =>
      drawLayer(sheet, this),
    );
    this.zoom.refit();
    if (!this.page || !this.pages.sheets.has(this.page)) this.page = pages[0]?.id;
    this.here = {};
    this.placeInView();
  }

  *notesOn(page: string): Generator<[string, Note]> {
    const notes = new Map<string, Note | null>(Object.entries(this.file.notes));
    for (const change of this.outbox.unanswered()) {
      if (change.kind === "note") notes.set(change.id, change.note);
    }
    for (const [id, note] of notes) if (note?.page === page) yield [id, note];
  }

  valueOf(field: string): string | undefined {
    const waits = this.outbox
      .unanswered()
      .findLast((change) => change.kind === "field" && change.name === field);
    if (waits?.kind === "field") return waits.value ?? "";
    return this.file.fields[field];
  }

  fill(name: string, value: string): void {
    this.change({ kind: "field", name, value });
  }

  press(id: string, note: Note): void {
    this.placeAt({ page: note.page, note: id });
    if (!this.canEdit) return;
    const text = window.prompt(say("Note"), note.text);
    if (text !== null) this.change({ kind: "note", id, note: text ? { ...note, text } : null });
  }

  goTo(place: Annotation["dest"]): void {
    this.pages?.goTo(place).catch(console.error);
  }

  private addNote(page: string, [x, y]: Point): void {
    this.tools.pick("read");
    const text = window.prompt(say("Note"));
    if (!text) return;
    const rect: Rect = [x, y - NOTE_POINTS, x + NOTE_POINTS, y];
    const note = { page, kind: "Text", rect, text, color: NOTE_COLOR, author: "" };
    this.change({ kind: "note", id: crypto.randomUUID(), note });
  }

  private change(change: Change): void {
    if (!this.canEdit) return;
    this.outbox.add(change);
    this.client.pull();
    if (change.kind === "note") this.redraw(change);
  }

  private redraw(change: Change): void {
    for (const sheet of this.pages?.sheets.values() ?? []) {
      if (change.kind === "note") drawNotes(sheet, this);
      else if (change.kind === "field") drawFields(sheet, this, change.name);
    }
  }

  batch(): unknown | null {
    return this.outbox.batch();
  }

  apply(changed: Changed, own: boolean): void {
    if (own) this.outbox.answered();
    const changes = partsOf(changed.body as Change | Group<Change>);
    let anew = false;
    for (const change of changes) {
      if (change.kind === "worked" && change.work.kind === "redact") {
        this.dropDrafts(change.work.page, change.work.rects);
      }
      anew = changeFile(this.file, change) || anew;
    }
    if (anew) {
      this.open();
      this.bar.update();
    } else if (!own) {
      for (const change of changes) this.redraw(change);
    }
  }

  /** What someone wrote where a redaction has gone over it must not come back into the file. */
  private dropDrafts(page: string, rects: readonly Rect[]): void {
    const fields = this.pages?.sheets.get(page)?.annotations ?? [];
    let dropped = false;
    this.outbox.move((draft) => {
      const gone =
        draft.kind === "note"
          ? draft.note?.page === page && meets(draft.note.rect, rects)
          : draft.kind === "field" &&
            fields.some((field) => field.fieldName === draft.name && meets(field.rect, rects));
      dropped ||= gone;
      return gone ? null : draft;
    });
    if (dropped) this.status.kept("");
  }

  peers(people: readonly Peer[]): void {
    this.people = people;
    for (const sheet of this.pages?.sheets.values() ?? []) drawPeople(sheet, this);
  }

  // A form field counts once it is left, as in a browser.
  async leave(): Promise<void> {
    const field = document.activeElement;
    if (field instanceof HTMLElement && this.area.contains(field)) field.blur();
  }

  closed(): void {
    this.canEdit = false;
    this.tools.pick("read");
    for (const sheet of this.pages?.sheets.values() ?? []) drawFields(sheet, this);
    this.showBar();
  }

  selection(): string {
    return window.getSelection()?.toString() ?? "";
  }

  async pictures(): Promise<number> {
    await this.pages?.opened;
    await settled();
    await this.pages?.drawn();
    await settled();
    return this.file.pages.length;
  }

  async picture(index: number): Promise<Area> {
    const sheet = this.pages?.sheets.get(this.file.pages[index]?.id ?? "");
    if (!sheet) throw new Error(`There is no page ${index + 1}.`);
    return areaOf(sheet.element);
  }
}

export function createEditor(element: HTMLElement, client: Client): PdfEditor {
  return new PdfEditor(element, client);
}
