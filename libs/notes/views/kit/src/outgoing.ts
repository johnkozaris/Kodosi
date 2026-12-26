import type { FileMeta, Stroke, Target } from "@notes/contract";
import { say } from "@notes/words";
import { base64ToBytes, bytesToBase64 } from "./book/attachments";
import type { Book } from "./book/book";
import { dayOf } from "./dates";
import { inkImage } from "./ink/image";
import type { Editor } from "./page/editor";
import { nameFiles, plainTextOf } from "./page/lines";
import type { SharePayload } from "./share";

/** A message that a person goes on with in the chat. */
export interface Draft {
  readonly text: string;
  /** A picture of the handwriting, as a PNG in base64. */
  readonly ink?: string | undefined;
}

/** What the app does with things from the notes. */
export interface Sink {
  copy(text: string): Promise<void>;
  readonly close?: (() => void) | undefined;
  /** Opens the chat of a session or of Dosi, and begins a message in it if there is one. */
  readonly openChat?:
    | ((session: string | undefined, draft?: Draft) => Promise<boolean>)
    | undefined;
  readonly saveFile?: ((file: { name: string; mime: string; data: string }) => void) | undefined;
  readonly showFile?: ((path: string) => Promise<boolean> | boolean | void) | undefined;
}

const LOWERS_AFTER = 320;
const COPIED_FOR = 1200;
const MOST_PIXELS = 4 * 1024 * 1024;

/** A name that every system takes for a file. */
function fileName(title: string): string {
  const name = title.replace(/[\\/:*?"<>|\p{Cc}]+/gu, "-").trim();
  return [...name].slice(0, 60).join("");
}

/** What goes out of the notes: copies, files, and messages to agents. */
export class Outgoing {
  private savingInk = false;
  private lowering: ReturnType<typeof setTimeout> | undefined;
  private readonly copied = new WeakMap<HTMLElement, ReturnType<typeof setTimeout>>();
  private readonly book: Book;
  private readonly editor: Editor;
  private readonly paper: HTMLElement;
  private readonly sink: Sink;
  private readonly tell: (words: string) => void;

  constructor(
    book: Book,
    editor: Editor,
    paper: HTMLElement,
    sink: Sink,
    tell: (words: string) => void,
  ) {
    this.book = book;
    this.editor = editor;
    this.paper = paper;
    this.sink = sink;
    this.tell = tell;
  }

  /** The words that the person selected on the page or in its name. */
  get selection(): string {
    const words = this.editor.caret.selectedText().trim();
    const native = getSelection();
    if (words || !native?.anchorNode) return words;
    return this.editor.scroller?.contains(native.anchorNode) ? native.toString().trim() : "";
  }

  selected(words = this.selection): SharePayload {
    return this.payload(this.editor.leaf, words);
  }

  private title(leaf: string): string {
    const page = this.book.page(leaf);
    if (!page) return `${say("Daily note")} (${leaf.slice(4)})`;
    return page.name.trim() || say("Note");
  }

  note(leaf = this.editor.leaf): SharePayload {
    const words = this.book.body(leaf).text.trim();
    const named = this.book.page(leaf)?.name.trim();
    return this.payload(leaf, named ? `# ${this.title(leaf)}\n\n${words}` : words);
  }

  private payload(leaf: string, words: string): SharePayload {
    const { files } = this.book.body(leaf);
    const text = nameFiles(words, (id) => files[id]?.name).trim();
    const placed = nameFiles(words, (id) => {
      const { name, localPath } = files[id] ?? {};
      return localPath ? `${name} (${localPath})` : name;
    });
    // Room for handwriting is empty lines, which say nothing to an agent.
    const forAgent = placed.trim().replace(/\n{3,}/g, "\n\n");
    return { title: this.title(leaf), text, plainText: plainTextOf(text), forAgent };
  }

  /** A note that may have to be read first. */
  async read(leaf: string): Promise<SharePayload | undefined> {
    const payload = (await this.book.read(leaf)) ? this.note(leaf) : undefined;
    if (payload?.text) return payload;
    this.tell(say("Nothing to send"));
    return undefined;
  }

  /** Hands the words to an agent at once, or begins a message with them in its chat. */
  async send(target: Target, { forAgent }: SharePayload, immediate: boolean): Promise<void> {
    const { id, name, session } = target;
    if (!forAgent) this.tell(say("Nothing to send"));
    else if (immediate)
      this.book.askAgent({ leaf: this.editor.leaf, target: id, text: forAgent, waits: false });
    else await this.showChat(session, name, { text: forAgent });
  }

  /** Opens a chat. The person hears when that did not work. */
  async showChat(session: string | undefined, name: string, draft?: Draft): Promise<void> {
    if (!(await this.openChat(session, draft)))
      this.tell(say("Could not open the chat with {name}.", { name }));
  }

  async openChat(session: string | undefined, draft?: Draft): Promise<boolean> {
    try {
      return (await this.sink.openChat?.(session, draft)) === true;
    } catch {
      return false;
    }
  }

  /** Gives a file to the app, or to the browser when there is none. */
  private save(name: string, mime: string, data: string): void {
    if (this.sink.saveFile) {
      this.sink.saveFile({ name, mime, data });
      return;
    }
    const url = URL.createObjectURL(new Blob([base64ToBytes(data)], { type: mime }));
    const link = document.createElement("a");
    link.href = url;
    link.download = name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    this.tell(say("Exported {name}", { name }));
  }

  export({ title, text }: SharePayload): void {
    const name = fileName(title).replace(/(\.md)?$/, ".md");
    this.save(name, "text/markdown", bytesToBase64(new TextEncoder().encode(text)));
  }

  saveAttachment(id: string, { name, mime }: FileMeta): void {
    const file = this.book.files.get(id);
    if (file) this.save(name, mime, file.data);
  }

  async showAttachment(path: string): Promise<void> {
    if ((await this.sink.showFile?.(path)) === false)
      this.tell(say("This file is not on this computer."));
  }

  /** Strokes as a PNG in base64, smaller when it would have more letters than that. */
  async image(strokes: readonly Stroke[], most = Infinity): Promise<string> {
    for (let pixels = MOST_PIXELS; pixels > 1; pixels /= 2) {
      const png = await inkImage(strokes, this.paper, pixels);
      if (!png) break;
      if (png.length <= most) return png;
    }
    throw new Error();
  }

  async saveInk(strokes: readonly Stroke[]): Promise<void> {
    if (!strokes.length || this.savingInk) return;
    this.savingInk = true;
    const { leaf } = this.editor;
    const day = leaf.startsWith("day:") ? leaf.slice(4) : dayOf(new Date());
    const name = `${fileName(this.book.page(leaf)?.name || day)}.png`;
    try {
      this.save(name, "image/png", await this.image(strokes));
    } catch {
      this.tell(say("Could not save the drawing."));
    } finally {
      this.savingInk = false;
    }
  }

  /** Copies, and then lets the app put the notes away. */
  async copy(text: string, key?: HTMLElement): Promise<void> {
    if (!(await this.toClipboard(text, key)) || !this.sink.close) return;
    clearTimeout(this.lowering);
    this.lowering = setTimeout(this.sink.close, LOWERS_AFTER);
  }

  /** The notes show again, so they stay. */
  stay(): void {
    clearTimeout(this.lowering);
  }

  async toClipboard(text: string, key?: HTMLElement): Promise<boolean> {
    if (!text.trim()) return false;
    try {
      await this.sink.copy(text);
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
