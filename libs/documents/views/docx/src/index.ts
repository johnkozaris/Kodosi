import { type Fitting, Zoom } from "@documents/bar";
import {
  type Area,
  areaOf,
  type Client,
  clickedLink,
  followLink,
  type Person,
  type Pictures,
  type Sent,
  settled,
} from "@documents/client";
import { SharedText } from "@documents/peers";
import { Editor, Extension } from "@tiptap/core";
import type { Node as ProseNode } from "@tiptap/pm/model";
import { Plugin } from "@tiptap/pm/state";
import type { EditorView } from "@tiptap/pm/view";
import { DocxBar } from "./bar";
import * as commands from "./commands";
import { PAGE_GAP, pages } from "./pages";
import { fitsPastes, writablePicture } from "./paste";
import { extensions } from "./schema";
import { type DocxView, pageSize, styleSheet } from "./styles";
import "./docx.css";

interface Snapshot {
  doc: Record<string, unknown>;
  view: DocxView;
}

const PAGE_INSET = 16;
const MOST_PAUSES = 30;
const PAUSE_MS = 100;

function blockIds(): Plugin {
  return new Plugin({
    appendTransaction(transactions, _old, state) {
      if (!transactions.some((transaction) => transaction.docChanged)) return null;
      const seen = new Set<string>();
      let transaction = state.tr;
      let position = 0;
      state.doc.forEach((node) => {
        const id = node.attrs.id as string | null | undefined;
        if (id === undefined) return;
        if (id === null || seen.has(id)) {
          transaction = transaction.setNodeAttribute(position, "id", crypto.randomUUID());
        } else {
          seen.add(id);
        }
        position += node.nodeSize;
      });
      if (!transaction.docChanged) return null;
      return transaction;
    },
  });
}

function imagesPlugin(client: Client): Plugin {
  const urls = new Map<string, string>();
  const pending = new Map<string, Promise<string>>();
  let destroyed = false;

  const urlFor = (asset: string): Promise<string> => {
    const cached = urls.get(asset);
    if (cached) return Promise.resolve(cached);
    let inflight = pending.get(asset);
    if (!inflight) {
      inflight = client
        .asset(asset)
        .then((bytes) => {
          const url = URL.createObjectURL(new Blob([bytes as Uint8Array<ArrayBuffer>]));
          if (destroyed) {
            URL.revokeObjectURL(url);
            throw new Error("closed");
          }
          urls.set(asset, url);
          return url;
        })
        .finally(() => {
          pending.delete(asset);
        });
      pending.set(asset, inflight);
    }
    return inflight;
  };

  const load = (root: HTMLElement) => {
    for (const image of root.querySelectorAll<HTMLImageElement>("img[data-asset]:not([src])")) {
      const asset = image.dataset.asset;
      if (!asset) continue;
      image.src = "data:,";
      urlFor(asset).then(
        (url) => {
          if (!destroyed) image.src = url;
        },
        (error) => {
          if (!destroyed) console.error(error);
        },
      );
    }
  };
  return new Plugin({
    view(view) {
      load(view.dom);
      return {
        update: () => load(view.dom),
        destroy: () => {
          destroyed = true;
          for (const url of urls.values()) URL.revokeObjectURL(url);
          urls.clear();
          pending.clear();
        },
      };
    },
  });
}

class DocxEditor extends SharedText<Snapshot> implements Pictures {
  private readonly root: HTMLElement;
  private editor: Editor | undefined;
  private readonly bar: DocxBar;
  private readonly page = document.createElement("div");
  private readonly sheet = document.createElement("div");
  private readonly zoom: Zoom;
  private readonly look = document.createElement("style");
  private sizing: ResizeObserver | undefined;
  private scale = 1;
  private design: DocxView = { styles: null, numbering: null, page: null };
  private shape = pageSize(this.design);
  private pageAreas: Area[] = [];

  constructor(root: HTMLElement, client: Client) {
    super(root, client);
    this.root = root;
    this.page.className = "document-page docx-page";
    this.sheet.className = "docx-sheet";
    this.page.append(this.sheet);
    this.zoom = new Zoom({
      area: this.page,
      inset: PAGE_INSET,
      fits: () => this.fits(),
      scale: (scale) => this.scaleTo(scale),
    });
    this.bar = new DocxBar([this.zoom.element, this.status.element]);
    root.append(this.bar.element, this.page, this.look);
    new MutationObserver(() => this.zoom.refit()).observe(root, { attributeFilter: ["data-fit"] });
  }

  protected get view(): EditorView | undefined {
    return this.editor?.view;
  }

  private keyed(run: (editor: Editor) => void): () => boolean {
    return () => {
      const editor = this.editor;
      if (!editor?.isEditable) return false;
      run(editor);
      return true;
    };
  }

  private keys(): Record<string, () => boolean> {
    const lists = commands.listsOf(this.design);
    const list = (id: string | null) =>
      this.keyed((editor) => {
        if (id) commands.toggleList(editor, id);
      });
    return {
      "Mod-b": this.keyed((editor) => commands.toggleMark(editor, "bold")),
      "Mod-i": this.keyed((editor) => commands.toggleMark(editor, "italic")),
      "Mod-u": this.keyed((editor) => commands.toggleMark(editor, "underline")),
      "Shift-Mod-x": this.keyed((editor) => commands.toggleMark(editor, "strike")),
      "Shift-Mod-l": this.keyed((editor) => commands.setAlign(editor, "left")),
      "Shift-Mod-e": this.keyed((editor) => commands.setAlign(editor, "center")),
      "Shift-Mod-r": this.keyed((editor) => commands.setAlign(editor, "right")),
      "Shift-Mod-j": this.keyed((editor) => commands.setAlign(editor, "both")),
      "Shift-Mod-8": list(lists.bullets),
      "Shift-Mod-7": list(lists.numbers),
      Tab: this.keyed((editor) => {
        if (commands.inListAt(editor.state)) commands.shiftLevel(editor, 1);
        else editor.chain().focus().insertContent({ type: "tab" }).run();
      }),
      "Shift-Tab": this.keyed((editor) => commands.shiftLevel(editor, -1)),
    };
  }

  override load(snapshot: unknown, person: Person, sent: Sent): void {
    super.load(snapshot, person, sent);
    const assets = new Set<string>();
    this.view?.state.doc.descendants((node) => {
      if (typeof node.attrs.asset === "string") assets.add(node.attrs.asset);
    });
    this.client.retainAssets(assets);
  }

  protected open(snapshot: Snapshot, person: Person): EditorView {
    this.editor?.destroy();
    this.editor = undefined;
    this.design = snapshot.view;
    this.look.textContent = styleSheet(snapshot.view);
    const client = this.client;
    this.shape = pageSize(snapshot.view);
    const lookOf = (block: ProseNode) =>
      snapshot.view.styles?.styles[(block.attrs.style as string | null) ?? ""];
    this.editor = new Editor({
      element: this.sheet,
      extensions: [
        ...extensions,
        Extension.create({
          name: "documentCollab",
          addProseMirrorPlugins: () => [
            ...this.plugins(this.keys()),
            blockIds(),
            imagesPlugin(client),
            fitsPastes((asset) => writablePicture(client.heldAsset(asset))),
            followsLinks(),
            pages(
              this.shape,
              {
                keepNext: (block) => lookOf(block)?.keepNext === true,
                startsPage: (block) =>
                  block.attrs.pageBreak === true || lookOf(block)?.pageBreak === true,
              },
              () => !this.fitted(),
            ),
          ],
        }),
      ],
      content: snapshot.doc,
      editable: person.canEdit,
      enableInputRules: false,
      enablePasteRules: false,
      onTransaction: ({ transaction }) => {
        this.send(transaction);
        this.bar.update();
      },
    });
    this.bar.show(this.editor, snapshot.view, person.canEdit);
    this.sizing?.disconnect();
    this.sizing = new ResizeObserver(() => this.sizeSheet());
    this.sizing.observe(this.editor.view.dom);
    this.zoom.refit();
    return this.editor.view;
  }

  private scaleTo(scale: number): void {
    this.scale = scale;
    const root = this.editor?.view.dom;
    if (!root) return;
    const room = this.page.clientWidth - 2 * PAGE_INSET;
    root.style.width = this.fitted() ? `${room / scale}px` : "";
    root.style.transform = `scale(${scale})`;
    root.dataset.scale = String(scale);
    this.sizeSheet();
  }

  private sizeSheet(): void {
    const root = this.editor?.view.dom;
    if (!root) return;
    this.sheet.style.width = `${root.offsetWidth * this.scale}px`;
    this.sheet.style.height = `${root.offsetHeight * this.scale}px`;
  }

  private fitted(): boolean {
    return this.root.hasAttribute("data-fit");
  }

  private fits(): Record<Fitting, number> {
    if (this.fitted()) return { width: 1, page: 1 };
    const width = (this.page.clientWidth - 2 * PAGE_INSET) / this.shape.width;
    const height = (this.page.clientHeight - 2 * PAGE_INSET) / this.shape.height;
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
    const root = this.editor?.view.dom;
    if (!root) return [];
    const zoom = this.scale;
    const sheet = areaOf(root);
    const tops = [sheet.y];
    const bottoms: number[] = [];
    for (const space of root.querySelectorAll<HTMLElement>(".page-space")) {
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

  closed(): void {
    this.editor?.setEditable(false);
    if (this.editor) this.bar.show(this.editor, this.design, false);
  }
}

function followsLinks(): Plugin {
  return new Plugin({
    props: {
      handleClick(view, _position, event) {
        const link = clickedLink(view, event);
        if (!link) return false;
        followLink(link.attrs.href as string);
        return true;
      },
    },
  });
}

export function createEditor(element: HTMLElement, client: Client): DocxEditor {
  return new DocxEditor(element, client);
}
