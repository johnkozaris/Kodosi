import {
  type Artwork,
  MOST_FILE_BYTES,
  MOST_NAME_CHARS,
  MOST_PAGES,
  type PageEntry,
} from "@notes/contract";
import { say } from "@notes/words";
import type { Answered } from "./agents/dock";
import {
  base64ToBytes,
  type PickedFile,
  type PreparedAttachment,
  prepareAttachment,
} from "./book/attachments";
import type { Book } from "./book/book";
import { blankPage } from "./book/list";
import { isSketch, readSketch } from "./ink/pencil";
import type { Editor } from "./page/editor";
import { parseImportedMarkdown } from "./page/lines";

/** A note in Markdown. One without a text could not be read. */
interface ImportedMarkdown {
  readonly name: string;
  readonly text?: string | null | undefined;
}

/**
 * What the app gives. A browser asks the person itself. A picked file with more than `most` bytes
 * comes by its name only, unless it is a picture.
 */
export interface Source {
  readonly pickFile?: ((most: number) => Promise<readonly PickedFile[] | undefined>) | undefined;
  readonly readClipboardImage?: (() => Promise<PickedFile | null | undefined>) | undefined;
  readonly importMarkdown?:
    | ((most: number) => Promise<readonly ImportedMarkdown[] | undefined>)
    | undefined;
}

interface Hooks {
  tell(words: string): void;
  /** The category that new notes get. */
  category(): string;
  /** Notes are here now, and this is the first of them. */
  imported(leaf: string): void;
}

const MOST_FILES = 20;
const MB = 1024 * 1024;
const MOST_NOTE_BYTES = MB / 4;
const MOST_PICTURE_BYTES = 25 * MB;
const MOST_READ_BYTES = 30 * MB;

function pictureType(name: string): string {
  const kind = name.split(".").at(-1)?.toLowerCase();
  return `image/${kind === "svg" ? "svg+xml" : kind === "jpg" ? "jpeg" : kind}`;
}

/** A field that asks for files. It has to be in the page while it does. */
function chooser(accept: string, take: (files: File[]) => void): HTMLInputElement {
  const field = document.createElement("input");
  field.type = "file";
  field.accept = accept;
  field.multiple = true;
  field.hidden = true;
  field.addEventListener("change", () => {
    const files = [...(field.files ?? [])];
    field.value = "";
    if (files.length) take(files);
  });
  return field;
}

/** The files that can be read, alone and together, and the names of the others. */
function small(
  files: readonly File[],
  most: (file: File) => number,
): { fit: File[]; refused: string[] } {
  let room = MOST_READ_BYTES;
  const [fit, refused]: [File[], string[]] = [[], []];
  for (const file of files.slice(0, MOST_FILES)) {
    if (file.size > Math.min(most(file), room)) refused.push(file.name);
    else {
      room -= file.size;
      fit.push(file);
    }
  }
  return { fit, refused };
}

export function noRoom(): string {
  return say(
    "Your notebook has the most pages that it can have ({most}). Remove a page to make a new one.",
    { most: MOST_PAGES },
  );
}

/** What comes to the notes from outside: files, pictures, sketches, and whole notes in Markdown. */
export class Incoming {
  private asked = "";
  private readonly files = chooser("", (files) => this.attach(files, undefined, this.asked));
  private readonly notes = chooser(".md,.markdown,.txt,text/markdown,text/plain", (files) =>
    this.addNotes(files),
  );
  readonly fields = [this.files, this.notes];
  private readonly book: Book;
  private readonly editor: Editor;
  private readonly source: Source;
  private readonly hooks: Hooks;

  constructor(book: Book, editor: Editor, source: Source, hooks: Hooks) {
    this.book = book;
    this.editor = editor;
    this.source = source;
    this.hooks = hooks;
  }

  pickFiles(): void {
    this.asked = this.editor.leaf;
    if (this.source.pickFile) void this.book.transfer(this.fromApp(this.source.pickFile));
    else this.files.click();
  }

  pickNotes(): void {
    if (this.source.importMarkdown)
      void this.book.transfer(this.notesFromApp(this.source.importMarkdown));
    else this.notes.click();
  }

  attach(files: readonly File[], surface?: string, leaf = this.editor.leaf): void {
    void this.book.transfer(this.read(files, leaf, surface));
  }

  addNotes(files: readonly File[]): void {
    void this.book.transfer(this.readNotes(files));
  }

  private async fromApp(pick: NonNullable<Source["pickFile"]>): Promise<void> {
    const leaf = this.asked;
    for (const item of (await pick(MOST_FILE_BYTES))?.slice(0, MOST_FILES) ?? []) {
      if (isSketch(item.name) && item.data && this.editor.leaf === leaf)
        this.putSketch(item.name, base64ToBytes(item.data));
      else await this.put(leaf, await prepareAttachment(item));
    }
  }

  private async read(files: readonly File[], leaf: string, surface?: string): Promise<void> {
    const most = ({ name, type }: File) =>
      type.startsWith("image/") || isSketch(name) ? MOST_PICTURE_BYTES : MOST_FILE_BYTES;
    const { fit, refused } = small(files, most);
    if (refused.length)
      this.hooks.tell(say("Could not attach {name}", { name: refused.join(", ") }));
    for (const file of fit) {
      if (!isSketch(file.name)) await this.put(leaf, await prepareAttachment(file), surface);
      else {
        const source = new Uint8Array(await file.arrayBuffer());
        if (this.editor.leaf === leaf) this.putSketch(file.name, source, surface);
      }
    }
  }

  /** Takes a pasted file, or the picture that only the app can read from the clipboard. */
  paste(event: ClipboardEvent): void {
    const carried = event.clipboardData;
    let files = [...(carried?.files ?? [])];
    if (!files.length)
      files = [...(carried?.items ?? [])].flatMap((item) => item.getAsFile() ?? []);
    const { readClipboardImage } = this.source;
    if (files.length) this.attach(files);
    else if (readClipboardImage && !carried?.getData("text/plain"))
      void this.book.transfer(this.pasteFromApp(readClipboardImage));
    else return;
    event.preventDefault();
  }

  private async pasteFromApp(readImage: NonNullable<Source["readClipboardImage"]>): Promise<void> {
    const { leaf } = this.editor;
    const picked = await readImage();
    if (picked) await this.put(leaf, await prepareAttachment(picked));
  }

  fromCanvas(surface: string | undefined, { name }: Artwork, data: string | undefined): void {
    const { writable, inks } = this.editor;
    if (!writable || (surface && !inks[surface])) return;
    try {
      const bytes = base64ToBytes(data ?? "");
      if (!bytes.length) throw new Error();
      if (isSketch(name)) {
        this.putSketch(name, bytes, surface);
        return;
      }
      this.attach([new File([bytes], name, { type: pictureType(name) })], surface);
    } catch {
      // What came only in part must not replace what is on the page.
      this.hooks.tell(say("Could not import {name}", { name }));
    }
  }

  /** Adds an answer, with what the agent drew for it, below all that is on the page. Says whether it is there. */
  async answer({ name: by, text, artwork }: Answered): Promise<boolean> {
    const { leaf } = this.editor;
    const data = artwork && (await this.book.picture(artwork.id));
    const drawn = artwork && data ? { name: artwork.name, bytes: base64ToBytes(data) } : undefined;
    const sketch =
      drawn && isSketch(drawn.name) ? readSketch(new TextDecoder().decode(drawn.bytes)) : undefined;
    let file: PreparedAttachment | undefined;
    if (drawn && !sketch) {
      const type = pictureType(drawn.name);
      file = await prepareAttachment(new File([drawn.bytes], drawn.name, { type }));
    }
    if (this.editor.leaf !== leaf) return false;
    if (artwork && !sketch && !file?.synced) {
      file = undefined;
      this.hooks.tell(say("Could not import {name}", { name: artwork.name }));
    }
    if (file) this.keep(file);
    return this.place(leaf, () => this.editor.inserts.answer({ by, text, sketch, file }));
  }

  private keep({ id, meta, data }: PreparedAttachment): void {
    this.book.files.keep({ id, name: meta.name, mime: meta.mime, size: meta.size, data });
  }

  private putSketch(name: string, source: Uint8Array, surface?: string): void {
    const sketch = readSketch(new TextDecoder().decode(source));
    if (!sketch) {
      this.hooks.tell(say("Could not import {name}", { name }));
      return;
    }
    void this.place(this.editor.leaf, () => {
      if (surface) this.editor.inserts.illustrate(surface, sketch);
      else this.editor.inserts.sketch(sketch);
    });
  }

  private async put(leaf: string, picked: PreparedAttachment, surface?: string): Promise<void> {
    const { id, meta, synced } = picked;
    if (!synced && !meta.localPath) {
      this.hooks.tell(say("Could not attach {name}", { name: meta.name }));
      return;
    }
    const here = this.editor.leaf === leaf;
    if (surface && !(here && this.editor.inks[surface])) return;
    this.keep(picked);
    await this.place(leaf, () => {
      if (here) {
        this.editor.inserts.file(id, meta, surface);
        return;
      }
      const { text, ink, files } = this.book.body(leaf);
      const line = `![](file:${id})`;
      this.book.write(leaf, {
        text: text.trim() ? `${text}\n${line}` : line,
        ink,
        files: { ...files, [id]: meta },
      });
    });
  }

  /**
   * Puts something on a page at once, and says whether it stays. What has no room there goes again,
   * unless somebody wrote on.
   */
  private async place(leaf: string, put: () => void): Promise<boolean> {
    const before = this.book.body(leaf);
    put();
    const after = this.book.body(leaf);
    if (after === before) return false;
    if ((await this.book.drafts.saved(leaf)) !== false) return true;
    if (this.book.body(leaf) === after) this.book.write(leaf, before);
    this.hooks.tell(say("This page is full."));
    return false;
  }

  private async notesFromApp(ask: NonNullable<Source["importMarkdown"]>): Promise<void> {
    await this.import((await ask(MOST_NOTE_BYTES)) ?? []);
  }

  private async readNotes(files: readonly File[]): Promise<void> {
    const { fit, refused } = small(files, () => MOST_NOTE_BYTES);
    const read = async (file: File) => ({
      name: file.name,
      text: await file.text().catch(() => undefined),
    });
    const unread = refused.map((name) => ({ name }));
    await this.import([...(await Promise.all(fit.map(read))), ...unread]);
  }

  private async import(docs: readonly ImportedMarkdown[]): Promise<void> {
    const failed: string[] = [];
    const tellFailed = () => {
      if (failed.length)
        this.hooks.tell(say("Could not import {name}", { name: failed.join(", ") }));
    };
    const room = MOST_PAGES - this.book.pages.length;
    if (docs.length > room) this.hooks.tell(noRoom());
    const category = this.hooks.category();
    const notes = docs.slice(0, room).flatMap(({ name: file, text }) => {
      if (typeof text !== "string") {
        failed.push(file);
        return [];
      }
      const { title, body } = parseImportedMarkdown(file, text);
      const name = [...title].slice(0, MOST_NAME_CHARS).join("");
      return { entry: blankPage({ name, category }), body };
    });
    tellFailed();
    const { leaf: shown } = this.editor;
    if (!notes.length || !this.book.add(notes.map(({ entry }) => entry))) return;
    const saved = await Promise.all(
      notes.map(({ entry, body }) => {
        const leaf = `page:${entry.id}`;
        this.book.write(leaf, { text: body, ink: {}, files: {} });
        return this.book.drafts.saved(leaf);
      }),
    );
    const gone: string[] = [];
    const kept: PageEntry[] = [];
    for (const [at, { entry }] of notes.entries()) {
      const name = entry.name || say("Note");
      if (saved[at]) kept.push(entry);
      // Nobody knows about a note that was not answered, so it stays.
      else if (saved[at] === undefined) this.hooks.tell(say("Still saving {name}…", { name }));
      else {
        gone.push(`page:${entry.id}`);
        failed.push(name);
      }
    }
    if (gone.length) tellFailed();
    this.book.remove(...gone);
    const [first] = kept;
    if (first && this.editor.leaf === shown) this.hooks.imported(`page:${first.id}`);
    if (first && kept.length === docs.length)
      this.hooks.tell(
        kept.length === 1
          ? say("Imported {name}", { name: first.name || say("Note") })
          : say("Imported {count} notes", { count: kept.length }),
      );
  }
}
