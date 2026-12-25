import {
  type Area,
  areaOf,
  type Client,
  type Editor,
  element,
  followLink,
  type Group,
  Outbox,
  opensLink,
  type Person,
  type Pictures,
  partsOf,
  type Sent,
  Status,
  settled,
} from "@documents/client";
import type { Changed, Peer } from "@documents/contract";
import { XlsxBar } from "./bar";
import {
  type Change,
  moveChange,
  movesLines,
  type Place,
  SheetFitting,
  type Snapshot,
  touches,
  typedIn,
} from "./change";
import { changesOf } from "./edits";
import { Grid, type Hand } from "./grid";
import { type LinkTarget, linkAt, linksOf, moveLinks, placeIn, type SheetLink } from "./links";
import { People } from "./people";
import "./xlsx.css";

/** Changes that come together. The own ones are an answer, and the grid shows them already. */
interface Ordered {
  rev: number;
  changes: Change[];
  own: boolean;
}

interface Cell {
  sheet: string;
  row: number;
  column: number;
}

/** Changes of the file for which the grid has to open it again, as for another order of the sheets. */
const WHOLE = new Set(["dateSystem", "styles"]);

class XlsxEditor implements Editor, Pictures, Hand {
  readonly status: Status;
  private readonly root: HTMLElement;
  private readonly client: Client;
  private readonly canvas = element("div", "xlsx-canvas");
  private readonly people = new People();
  private readonly bar: XlsxBar;
  private readonly outbox = new Outbox<Change>();
  private grid: Grid | undefined;
  private links: readonly SheetLink[] = [];
  private canEdit = false;
  private outOfDate = false;
  private rev = 0;
  private here: Place | null = null;
  private placeWaits = false;
  /** The cell that someone types in. What others do to it, and all after that, is held until then. */
  private cell: Cell | null = null;
  private held: Ordered[] = [];
  private keys: Pick<MouseEvent, "metaKey" | "ctrlKey"> = { metaKey: false, ctrlKey: false };

  constructor(root: HTMLElement, client: Client) {
    this.root = root;
    this.client = client;
    this.status = new Status(root);
    this.bar = new XlsxBar(this.status);
    const holder = element("div", "xlsx-holder", this.canvas, this.people.element);
    root.append(this.bar.element, holder);
    this.canvas.addEventListener(
      "pointerdown",
      ({ metaKey, ctrlKey }) => {
        this.keys = { metaKey, ctrlKey };
        this.grid?.takesFocus(true);
      },
      { capture: true },
    );
    root.addEventListener("focusin", ({ target }) => {
      if (target instanceof Node && !this.canvas.contains(target)) this.grid?.takesFocus(false);
    });
    new ResizeObserver(() => this.people.update()).observe(holder);
    new MutationObserver(() => this.grid?.darken(this.dark())).observe(root, {
      attributeFilter: ["data-scheme", "data-dark-pages"],
    });
  }

  private dark(): boolean {
    if (!this.root.hasAttribute("data-dark-pages")) return false;
    const scheme = this.root.dataset.scheme;
    return scheme ? scheme === "dark" : window.matchMedia("(prefers-color-scheme: dark)").matches;
  }

  load(raw: unknown, { canEdit }: Person, sent: Sent): void {
    const snapshot = raw as Snapshot;
    if (this.held.some(({ own }) => own)) this.outbox.answered();
    const waiting = this.outbox.unanswered();
    const dropped = this.outbox.loaded(sent);
    if (dropped) this.outbox.clear();
    const sheets = snapshot.sheets.map(({ id }) => id);
    const fitting = new SheetFitting(sheets, this.grid?.numberedLooks ?? [], snapshot.looks);
    this.outbox.move((change) => fitting.fit(change));
    const lost = dropped ? waiting : fitting.lost;
    if (lost.length > 0) this.status.kept(typedIn(lost));
    const chosen = this.outOfDate ? this.here : null;
    this.grid?.close();
    this.canEdit = canEdit;
    this.outOfDate = false;
    this.rev = 0;
    this.here = null;
    this.placeWaits = false;
    this.cell = null;
    this.held = [];
    this.links = snapshot.sheets.flatMap(linksOf);
    const grid = new Grid(this.canvas, snapshot, { canEdit, dark: this.dark() }, this);
    this.grid = grid;
    this.people.open(grid);
    for (const change of this.outbox.unanswered()) {
      grid.show(change);
      grid.followTables(change);
      this.links = moveLinks(this.links, change);
    }
    if (chosen) grid.choose(chosen);
    this.bar.show(grid.control, canEdit);
  }

  changed(id: string, params: Record<string, unknown>): void {
    const changes = this.grid ? changesOf(this.grid, id, params) : [];
    if (changes.length === 0) return;
    this.outbox.add(...changes);
    for (const change of changes) this.follow(change, Number.POSITIVE_INFINITY);
    this.client.pull();
  }

  /** Moves what stands beside the cells with them. */
  private follow(change: Change, rev: number): void {
    this.grid?.followTables(change);
    this.people.move(change, rev);
    this.links = moveLinks(this.links, change);
  }

  chose(place: Place): void {
    this.here = place;
    this.sendPlace();
  }

  scrolled(): void {
    this.people.update();
  }

  acted(): void {
    this.bar.update();
  }

  typing(cell: Cell | null): void {
    this.cell = cell;
    if (cell) {
      this.sendPlace();
      return;
    }
    for (const ordered of this.held.splice(0)) {
      if (ordered.own) this.answered(ordered);
      else this.showForeign(ordered);
    }
    this.sendPlace();
    this.client.pull();
  }

  // What is being typed in a cell counts once the sheet is left, as it does when another cell is chosen.
  async leave(): Promise<void> {
    if (this.cell) await this.grid?.stopTyping();
  }

  private sendPlace(): void {
    if (!this.here) return;
    this.placeWaits = this.held.length > 0 || this.outbox.unanswered().some(movesLines);
    if (!this.placeWaits) {
      this.client.place(this.cell ? { ...this.here, editing: true } : this.here);
    }
  }

  pressed(sheet: string, row: number, column: number): void {
    const link = linkAt(this.links, sheet, row, column);
    if (link && opensLink(this.keys, this.canEdit)) this.goTo(link.to);
  }

  hovers(sheet: string, row: number, column: number): void {
    const to = linkAt(this.links, sheet, row, column)?.to;
    this.canvas.title = to ? ("href" in to ? to.href : to.location) : "";
  }

  private goTo(to: LinkTarget): void {
    if ("href" in to) {
      followLink(to.href);
      return;
    }
    const workbook = this.grid?.workbook;
    const { sheet, range } = placeIn(to.location);
    const target = sheet ? workbook?.getSheetByName(sheet) : workbook?.getActiveSheet();
    if (target && range) this.grid?.choose({ sheet: target.getSheetId(), ...range });
  }

  /** Nobody types, and the grid has to open the file again. */
  get needsSnapshot(): boolean {
    return this.outOfDate && !this.cell;
  }

  batch(): unknown | null {
    return this.outOfDate || this.held.length > 0 ? null : this.outbox.batch();
  }

  apply({ rev, body }: Changed, own: boolean): void {
    const changes = partsOf(body as Change | Group<Change>);
    if (!this.outOfDate) {
      this.outOfDate =
        changes.some((change) => WHOLE.has(change.kind) || "order" in change) ||
        !changes.every((change) => this.grid?.learnLooks(change));
      if (!this.outOfDate && !own) this.receive({ rev, changes, own });
    }
    if (own && this.held.length > 0) this.held.push({ rev, changes, own });
    else if (own) this.answered({ rev, changes, own });
    this.rev = rev;
  }

  private answered({ changes }: Ordered): void {
    this.outbox.answered();
    this.learn(changes);
    if (this.placeWaits) this.sendPlace();
  }

  private receive(ordered: Ordered): void {
    const { cell } = this;
    const meets = (change: Change) =>
      cell !== null && touches(change, cell.sheet, cell.row, cell.column);
    if (this.held.length > 0 || ordered.changes.some(meets)) this.held.push(ordered);
    else this.showForeign(ordered);
  }

  private showForeign({ rev, changes }: Ordered): void {
    for (const change of changes) {
      this.outbox.move((waiting) => moveChange(waiting, change));
      this.grid?.show(change, this.outbox.unanswered(), changes);
      this.follow(change, rev);
    }
    this.learn(changes);
  }

  /** Takes over names and tables as the host has them. What it had not heard of by then moves them again. */
  private learn(changes: readonly Change[]): void {
    const at = changes.findLastIndex(({ kind }) => kind === "workbook");
    const told = changes[at];
    if (told?.kind !== "workbook") return;
    const later = [...changes.slice(at + 1), ...this.outbox.unanswered()];
    // Moves on their way have moved the names in the library, and nothing here could do that again.
    if (told.names && !later.some(movesLines)) this.grid?.learnNames(told.names);
    if (!told.tables) return;
    this.grid?.learnTables(told.tables);
    for (const change of later) this.grid?.followTables(change);
  }

  peers(peers: readonly Peer[]): void {
    this.people.show(peers, this.rev, this.outbox.unanswered());
  }

  closed(): void {
    this.canEdit = false;
    this.grid?.readOnly();
    if (this.grid) this.bar.show(this.grid.control, false);
  }

  async pictures(): Promise<number> {
    await this.grid?.ready();
    return this.grid?.workbook?.getNumSheets() ?? 0;
  }

  async picture(index: number): Promise<Area> {
    const sheet = this.grid?.workbook?.getSheets()[index];
    if (!sheet) throw new Error(`There is no sheet ${index + 1}.`);
    this.grid?.choose({ sheet: sheet.getSheetId() });
    await settled();
    return areaOf(this.canvas);
  }

  selection(): string {
    const range = this.grid?.workbook?.getActiveSheet()?.getSelection()?.getActiveRange();
    return range?.getDisplayValues().flat().join("\t") ?? "";
  }
}

export function createEditor(element: HTMLElement, client: Client): XlsxEditor {
  return new XlsxEditor(element, client);
}
