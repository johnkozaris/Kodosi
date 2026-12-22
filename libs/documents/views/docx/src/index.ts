import { type Fitting, Zoom } from "@documents/bar";
import {
  type Area,
  areaOf,
  type Client,
  followLink,
  type Person,
  type Pictures,
  type Sent,
  settled,
  showPicture,
} from "@documents/client";
import { followsLinks, type Opened, SharedText } from "@documents/text";
import { DOMSerializer, Node as ProseNode } from "prosemirror-model";
import { type Command, Plugin } from "prosemirror-state";
import type { EditorView, NodeView } from "prosemirror-view";
import { DocxBar } from "./bar";
import * as commands from "./commands";
import { PAGE_GAP, pages } from "./pages";
import { fitsPastes, writablePicture } from "./paste";
import { picture, schema } from "./schema";
import { type DocxView, pageSize, styleSheet } from "./styles";
import "./docx.css";

interface Snapshot {
  doc: unknown;
  view: DocxView;
}

const PAGE_INSET = 16;
const MOST_PAUSES = 30;
const PAUSE_MS = 100;

/** Every block has a name of its own, also one that was split, pasted or typed. */
function blockIds(): Plugin {
  return new Plugin({
    appendTransaction(transactions, _old, { doc, tr }) {
      if (!transactions.some((transaction) => transaction.docChanged)) return null;
      const seen = new Set<string>();
      doc.forEach(({ attrs }, position) => {
        if (attrs.id === null || seen.has(attrs.id)) {
          tr.setNodeAttribute(position, "id", crypto.randomUUID());
        } else {
          seen.add(attrs.id);
        }
      });
      return tr.docChanged ? tr : null;
    },
  });
}

/** Shows a picture of the file once its bytes are here. */
function pictureView(node: ProseNode, client: Client): NodeView {
  const { dom } = DOMSerializer.renderSpec(document, picture(node));
  client
    .asset(node.attrs.asset)
    .then((bytes) => showPicture(dom as HTMLImageElement, bytes))
    .catch((error) => {
      if (dom.isConnected) console.error(error);
    });
  return { dom };
}

/** A key makes its change, and never what the browser would do with it. */
function key(edit: commands.Edit | null): Command {
  return (state, dispatch) => {
    const transaction = edit?.(state);
    if (transaction) dispatch?.(transaction);
    return true;
  };
}

function keysFor(design: DocxView): Record<string, Command> {
  const { bullets, numbers } = commands.listsOf(design);
  return {
    "Mod-b": key(commands.toggleMark("bold")),
    "Mod-i": key(commands.toggleMark("italic")),
    "Mod-u": key(commands.toggleMark("underline")),
    "Shift-Mod-x": key(commands.toggleMark("strike")),
    "Shift-Mod-l": key(commands.setAlign("left")),
    "Shift-Mod-e": key(commands.setAlign("center")),
    "Shift-Mod-r": key(commands.setAlign("right")),
    "Shift-Mod-j": key(commands.setAlign("both")),
    "Shift-Mod-8": key(bullets ? commands.toggleList(bullets) : null),
    "Shift-Mod-7": key(numbers ? commands.toggleList(numbers) : null),
    Tab: key(commands.tab),
    "Shift-Tab": key(commands.shiftLevel(-1)),
  };
}

class DocxEditor extends SharedText<Snapshot> implements Pictures {
  protected readonly bar: DocxBar;
  protected readonly holder = document.createElement("div");
  private readonly root: HTMLElement;
  private readonly page = document.createElement("div");
  private readonly zoom: Zoom;
  private readonly look = document.createElement("style");
  private readonly sizing = new ResizeObserver(() => this.sizeSheet());
  private scale = 1;
  private design: DocxView = { styles: null, numbering: null, page: null };
  private pageAreas: Area[] = [];

  constructor(root: HTMLElement, client: Client) {
    super(root, client);
    this.root = root;
    this.page.className = "document-page docx-page";
    this.holder.className = "docx-sheet";
    this.page.append(this.holder);
    this.zoom = new Zoom({
      area: this.page,
      inset: PAGE_INSET,
      fits: () => this.fits(),
      scale: (scale) => this.scaleTo(scale),
    });
    this.bar = new DocxBar(this.zoom, this.status);
    root.append(this.bar.element, this.page, this.look);
    new MutationObserver(() => this.zoom.refit()).observe(root, { attributeFilter: ["data-fit"] });
  }

  protected open({ doc, view }: Snapshot): Opened {
    const client = this.client;
    const text = ProseNode.fromJSON(schema, doc);
    const lookOf = (block: ProseNode) => view.styles?.styles[block.attrs.style ?? ""];
    this.design = view;
    this.look.textContent = styleSheet(view);
    return {
      doc: text,
      keys: keysFor(view),
      plugins: [
        blockIds(),
        fitsPastes((asset) => writablePicture(client.heldAsset(asset))),
        followsLinks(({ href }) => followLink(href)),
        pages(
          pageSize(view),
          {
            keepNext: (block) => lookOf(block)?.keepNext === true,
            startsPage: (block) => block.attrs.pageBreak || lookOf(block)?.pageBreak === true,
          },
          () => !this.fitted(),
        ),
      ],
      attributes: { class: "docx-text" },
      nodeViews: { image: (node) => pictureView(node, client) },
    };
  }

  protected showKeys(view: EditorView): void {
    this.bar.showFor(view, this.design);
  }

  override load(snapshot: unknown, person: Person, sent: Sent): void {
    super.load(snapshot, person, sent);
    this.sizing.disconnect();
    if (this.view) this.sizing.observe(this.view.dom);
    this.zoom.refit();
    const assets = new Set<string>();
    this.view?.state.doc.descendants(({ attrs }) => {
      if (typeof attrs.asset === "string") assets.add(attrs.asset);
    });
    this.client.retainAssets(assets);
  }

  private scaleTo(scale: number): void {
    this.scale = scale;
    const text = this.view?.dom;
    if (!text) return;
    const room = this.page.clientWidth - 2 * PAGE_INSET;
    text.style.width = this.fitted() ? `${room / scale}px` : "";
    text.style.transform = `scale(${scale})`;
    text.dataset.scale = String(scale);
    this.sizeSheet();
  }

  private sizeSheet(): void {
    const text = this.view?.dom;
    if (!text) return;
    this.holder.style.width = `${text.offsetWidth * this.scale}px`;
    this.holder.style.height = `${text.offsetHeight * this.scale}px`;
  }

  private fitted(): boolean {
    return this.root.hasAttribute("data-fit");
  }

  private fits(): Record<Fitting, number> {
    if (this.fitted()) return { width: 1, page: 1 };
    const sheet = pageSize(this.design);
    const width = (this.page.clientWidth - 2 * PAGE_INSET) / sheet.width;
    const height = (this.page.clientHeight - 2 * PAGE_INSET) / sheet.height;
    return { width, page: Math.min(width, height) };
  }

  async pictures(): Promise<number> {
    let last = "";
    for (let pause = 0; pause < MOST_PAUSES; pause++) {
      await settled(PAUSE_MS);
      this.pageAreas = this.pagesNow();
      const now = JSON.stringify(this.pageAreas);
      if (now === last) break;
      last = now;
    }
    return this.pageAreas.length;
  }

  async picture(index: number): Promise<Area> {
    const area = this.pageAreas[index];
    if (!area) throw new Error(`There is no page ${index + 1}.`);
    return area;
  }

  private pagesNow(): Area[] {
    const text = this.view?.dom;
    if (!text) return [];
    const zoom = this.scale;
    const sheet = areaOf(text);
    const tops = [sheet.y];
    const bottoms: number[] = [];
    for (const space of text.querySelectorAll<HTMLElement>(".page-space")) {
      const end = areaOf(space).y + Number(space.dataset.end ?? 0) * zoom;
      bottoms.push(end);
      tops.push(end + PAGE_GAP * zoom);
    }
    bottoms.push(sheet.y + sheet.height);
    return tops.map((top, index) => ({
      x: sheet.x,
      y: top,
      width: sheet.width,
      height: (bottoms[index] ?? top) - top,
    }));
  }
}

export function createEditor(element: HTMLElement, client: Client): DocxEditor {
  return new DocxEditor(element, client);
}
