import type { FileMeta, Stroke } from "@notes/contract";
import { say } from "@notes/words";
import { base64ToBytes, bytesToBase64 } from "./attachments";
import type { Book } from "./book";
import { dayOf } from "./dates";
import type { Editor } from "./editor";
import { inkImage } from "./ink-image";
import { plainTextOf } from "./lines";
import type { SharePayload, ShareTarget } from "./share";

/** What the app does with things from the notes. */
export interface Sink {
  copy(text: string): Promise<void>;
  readonly close?: (() => void) | undefined;
  readonly send?:
    | ((targetId: string, payload: SharePayload) => Promise<boolean> | boolean | void)
    | undefined;
  readonly saveFile?: ((file: { name: string; mime: string; data: string }) => void) | undefined;
  readonly showFile?: ((path: string) => Promise<boolean> | boolean | void) | undefined;
}

const LOWERS_AFTER = 320;
const COPIED_FOR = 1200;

function download(name: string, blob: Blob): void {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** What goes out of the notes: copies, files, and messages to agents. */
export class Outgoing {
  private readonly copied = new WeakMap<HTMLElement, ReturnType<typeof setTimeout>>();
  private savingInk = false;
  private lowering: ReturnType<typeof setTimeout> | undefined;
  private readonly book: Book;
  private readonly editor: Editor;
  private readonly paper: HTMLElement;
  private readonly host: Sink;
  private readonly tell: (words: string) => void;

  constructor(
    book: Book,
    editor: Editor,
    paper: HTMLElement,
    host: Sink,
    tell: (words: string) => void,
  ) {
    this.book = book;
    this.editor = editor;
    this.paper = paper;
    this.host = host;
    this.tell = tell;
  }

  /** The notes show again, so they stay. */
  stay(): void {
    clearTimeout(this.lowering);
  }

  async showAttachment(path: string): Promise<void> {
    if ((await this.host.showFile?.(path)) === false) {
      this.tell(say("This file is not on this computer."));
    }
  }

  saveAttachment(id: string, meta: FileMeta): void {
    const loaded = this.book.files.get(id);
    if (!loaded?.data) return;
    if (this.host.saveFile) {
      this.host.saveFile({ name: meta.name, mime: meta.mime, data: loaded.data });
      return;
    }
    download(meta.name, new Blob([base64ToBytes(loaded.data)], { type: meta.mime }));
  }

  currentSelectedText(): string {
    const editorSel = this.editor.caret.selectedText();
    if (editorSel.trim()) return editorSel;
    const native = getSelection();
    if (
      native &&
      !native.isCollapsed &&
      native.anchorNode &&
      this.editor.scroller?.contains(native.anchorNode)
    ) {
      return native.toString();
    }
    return "";
  }

  async buildLeafPayload(leaf: string): Promise<SharePayload | undefined> {
    if (await this.book.read(leaf)) {
      const payload = this.buildPayload("note", leaf);
      if (payload.text) return payload;
    }
    this.tell(say("Nothing to send"));
    return undefined;
  }

  buildPayload(scope: "note" | "selection", leaf = this.editor.leaf): SharePayload {
    const page = leaf.startsWith("page:")
      ? this.book.pages.find((p) => p.id === leaf.slice(5))
      : undefined;
    const title = page
      ? page.name.trim() || say("Note")
      : `${say("Daily note")} (${leaf.slice(4)})`;
    const bodyText =
      scope === "selection" ? this.currentSelectedText().trim() : this.book.body(leaf).text.trim();
    const fullMarkdown =
      scope === "selection" ? bodyText : page?.name.trim() ? `# ${title}\n\n${bodyText}` : bodyText;
    return {
      title,
      text: fullMarkdown.trim(),
      plainText: plainTextOf(fullMarkdown),
    };
  }

  async sendToTarget(target: ShareTarget, payload: SharePayload): Promise<void> {
    if (!payload.text.trim()) {
      this.tell(say("Nothing to send"));
      return;
    }
    if (!this.host.send) {
      await this.copy(payload.text);
      return;
    }
    try {
      const ok = await this.host.send(target.id, payload);
      if (ok === false) {
        this.tell(say("Could not send to {name}", { name: target.name }));
      } else if (payload.immediate) {
        this.tell(say("Sent to {name}", { name: target.name }));
      }
    } catch {
      this.tell(say("Could not send to {name}", { name: target.name }));
    }
  }

  exportPayload(payload: SharePayload): void {
    const safeName =
      payload.title
        .replace(/[^a-zA-Z0-9._ -]+/g, "")
        .trim()
        .slice(0, 60) || "note";
    const filename = safeName.endsWith(".md") ? safeName : `${safeName}.md`;
    if (this.host.saveFile) {
      const data = bytesToBase64(new TextEncoder().encode(payload.text));
      this.host.saveFile({ name: filename, mime: "text/markdown", data });
      return;
    }
    download(filename, new Blob([payload.text], { type: "text/markdown;charset=utf-8" }));
    this.tell(say("Exported {name}", { name: filename }));
  }

  async inkData(strokes: readonly Stroke[]): Promise<string> {
    const blob = await inkImage(strokes, this.paper);
    if (!blob) throw new Error();
    return bytesToBase64(new Uint8Array(await blob.arrayBuffer()));
  }

  async saveInk(strokes: readonly Stroke[]): Promise<void> {
    if (!strokes.length || this.savingInk) return;
    this.savingInk = true;
    const { leaf } = this.editor;
    const day = leaf.startsWith("day:") ? leaf.slice(4) : dayOf(new Date());
    const name = `${(this.book.page(leaf)?.name || day).replace(/[/\\:]/g, "-")}.png`;
    try {
      if (this.host.saveFile) {
        this.host.saveFile({ name, mime: "image/png", data: await this.inkData(strokes) });
      } else {
        const blob = await inkImage(strokes, this.paper);
        if (!blob) throw new Error();
        download(name, blob);
      }
    } catch {
      this.tell(say("Could not save the drawing."));
    } finally {
      this.savingInk = false;
    }
  }

  async copy(text: string, key?: HTMLElement): Promise<void> {
    if (!(await this.toClipboard(text, key))) return;
    const { close } = this.host;
    if (close) {
      clearTimeout(this.lowering);
      this.lowering = setTimeout(close, LOWERS_AFTER);
    }
  }

  async toClipboard(text: string, key?: HTMLElement): Promise<boolean> {
    if (!text.trim()) return false;
    try {
      await this.host.copy(text);
    } catch {
      this.tell(say("Could not copy"));
      return false;
    }
    this.tell(say("Copied"));
    if (key) {
      key.dataset.copied = "";
      clearTimeout(this.copied.get(key));
      this.copied.set(
        key,
        setTimeout(() => delete key.dataset.copied, COPIED_FOR),
      );
    }
    return true;
  }
}
