import {
  type Artwork,
  MOST_FILE_BYTES,
  MOST_NAME_CHARS,
  MOST_PAGES,
  type PageEntry,
} from "@notes/contract";
import { say } from "@notes/words";
import {
  base64ToBytes,
  type PickedFile,
  type PreparedAttachment,
  prepareAttachment,
} from "./attachments";
import type { Book } from "./book";
import type { Editor } from "./editor";
import { isSketch } from "./gallery";
import { parseImportedMarkdown } from "./lines";
import { readSketch } from "./pencil";

interface ImportedMarkdown {
  readonly name: string;
  readonly text: string;
}

/** What the app gives. A browser asks the person itself. */
export interface Source {
  readonly pickFile?: (() => Promise<readonly PickedFile[] | undefined>) | undefined;
  readonly readClipboardImage?: (() => Promise<PickedFile | null | undefined>) | undefined;
  readonly importMarkdown?: (() => Promise<readonly ImportedMarkdown[] | undefined>) | undefined;
}

interface Hooks {
  tell(words: string): void;
  /** The category that new notes get. */
  category(): string;
  /** A page is not what shows any more. */
  changed(leaf: string): void;
  /** Notes are here now, and this is the first of them. */
  imported(leaf: string): void;
}

/** What comes to the notes from outside: files, pictures, sketches, and whole notes in Markdown. */
export class Incoming {
  readonly fileInput = document.createElement("input");
  readonly mdInput = document.createElement("input");
  private readonly book: Book;
  private readonly editor: Editor;
  private readonly host: Source;
  private readonly hooks: Hooks;

  constructor(book: Book, editor: Editor, host: Source, hooks: Hooks) {
    this.book = book;
    this.editor = editor;
    this.host = host;
    this.hooks = hooks;
    this.fileInput.type = "file";
    this.fileInput.multiple = true;
    this.fileInput.hidden = true;

    this.mdInput.type = "file";
    this.mdInput.accept = ".md,.markdown,.txt,text/markdown,text/plain";
    this.mdInput.multiple = true;
    this.mdInput.hidden = true;
    this.mdInput.addEventListener("change", () => {
      const files = this.mdInput.files ? [...this.mdInput.files] : [];
      this.mdInput.value = "";
      if (files.length) void this.book.transfer(this.importMarkdownFiles(files));
    });
  }

  async triggerImportMarkdown(): Promise<void> {
    if (this.host.importMarkdown) {
      const docs = await this.host.importMarkdown();
      if (docs?.length) await this.importMarkdownDocs(docs);
      return;
    }
    this.mdInput.click();
  }

  async importMarkdownFiles(files: readonly File[]): Promise<void> {
    const MAX_MD_BYTES = 256 * 1024;
    let budget = 2 * 1024 * 1024;
    const docs: ImportedMarkdown[] = [];
    for (const file of files.slice(0, 20)) {
      if (file.size > MAX_MD_BYTES || file.size > budget) {
        this.hooks.tell(say("Could not import {name}", { name: file.name }));
        continue;
      }
      try {
        const text = await file.text();
        budget -= file.size;
        docs.push({ name: file.name, text });
      } catch {
        this.hooks.tell(say("Could not import {name}", { name: file.name }));
      }
    }
    if (docs.length) await this.importMarkdownDocs(docs);
  }

  private async importMarkdownDocs(docs: readonly ImportedMarkdown[]): Promise<void> {
    const category = this.hooks.category();
    const now = Date.now();
    const added: { entry: PageEntry; body: string }[] = [];
    let failed = 0;
    for (const doc of docs) {
      if (this.book.pages.length + added.length >= MOST_PAGES) {
        this.hooks.tell(
          say(
            "Your notebook has the most pages that it can have ({most}). Remove a page to make a new one.",
            { most: MOST_PAGES },
          ),
        );
        break;
      }
      const parsed = parseImportedMarkdown(doc.name, doc.text);
      added.push({
        entry: {
          id: crypto.randomUUID(),
          name: [...parsed.title].slice(0, MOST_NAME_CHARS).join(""),
          kind: "notes",
          createdAt: now,
          updatedAt: now,
          pinned: false,
          category,
        },
        body: parsed.body,
      });
    }
    if (!added.length) return;
    if (!this.book.add(added.map(({ entry }) => entry))) return;
    const selected = this.editor.leaf;
    const results = await Promise.all(
      added.map(({ entry, body }) => {
        const leaf = `page:${entry.id}`;
        this.book.edited(leaf, { text: body, ink: {}, files: {} });
        return this.book.drafts.saved(leaf);
      }),
    );
    const succeeded = added.filter((_, index) => results[index]);
    const rejectedIds = new Set<string>();
    for (const [index, item] of added.entries()) {
      if (results[index]) continue;
      failed += 1;
      const name = item.entry.name || say("Note");
      // Nobody knows about a page that was not answered, so it stays.
      if (results[index] === undefined) {
        this.hooks.tell(say("Still saving {name}…", { name }));
      } else {
        rejectedIds.add(item.entry.id);
        this.hooks.tell(say("Could not import {name}", { name }));
      }
    }
    if (rejectedIds.size > 0) {
      this.book.list(this.book.pages.filter((p) => !rejectedIds.has(p.id)));
    }
    const first = succeeded[0];
    if (first && selected === this.editor.leaf) this.hooks.imported(`page:${first.entry.id}`);
    if (succeeded.length > 0 && failed === 0) {
      this.hooks.tell(
        succeeded.length === 1
          ? say("Imported {name}", { name: first?.entry.name || say("Note") })
          : say("Imported {count} notes", { count: succeeded.length }),
      );
    }
  }

  /** Puts something on a page at once. What has no room there goes again, unless somebody wrote on. */
  private async place(leaf: string, put: () => void): Promise<void> {
    const before = this.book.body(leaf);
    put();
    const after = this.book.body(leaf);
    if (after === before || (await this.book.drafts.saved(leaf)) !== false) return;
    if (this.book.body(leaf) === after) {
      this.book.edited(leaf, before);
      this.hooks.changed(leaf);
    }
    this.hooks.tell(say("This page is full."));
  }

  private putSketch(name: string, source: string, surface?: string): void {
    const sketch = readSketch(source);
    if (!sketch) {
      this.hooks.tell(say("Could not import {name}", { name }));
      return;
    }
    void this.place(this.editor.leaf, () => {
      if (surface) this.editor.illustrate(surface, sketch);
      else this.editor.insertSketch(sketch);
    });
  }

  fromCanvas(surface: string | undefined, item: Artwork, data: string | null): void {
    if (!this.editor.writable || (surface && !this.editor.inks[surface])) return;
    const { name } = item;
    try {
      if (data) {
        const bytes = base64ToBytes(data);
        if (isSketch(name)) {
          this.putSketch(name, new TextDecoder().decode(bytes), surface);
          return;
        }
        const ext = name.split(".").at(-1)?.toLowerCase();
        const mime = ext === "svg" ? "image/svg+xml" : `image/${ext === "jpg" ? "jpeg" : ext}`;
        const file = new File([bytes], name, { type: mime });
        void this.book.transfer(this.attachBrowserFiles([file], surface));
        return;
      }
    } catch {
      // An incomplete transfer must not replace the current sketch.
    }
    this.hooks.tell(say("Could not import {name}", { name }));
  }

  async triggerFilePick(): Promise<void> {
    const targetLeaf = this.editor.leaf;
    if (this.host.pickFile) {
      const picked = await this.host.pickFile();
      if (!picked?.length) return;
      for (const item of picked.slice(0, 20)) {
        if (isSketch(item.name) && item.data && this.editor.leaf === targetLeaf) {
          this.putSketch(item.name, new TextDecoder().decode(base64ToBytes(item.data)));
          continue;
        }
        const prepared = await prepareAttachment(item);
        await this.commitAttachment(targetLeaf, prepared);
      }
      return;
    }
    const input = this.fileInput;
    input.onchange = () => {
      const files = Array.from(input.files ?? []);
      input.value = "";
      if (files.length)
        void this.book.transfer(this.attachBrowserFiles(files, undefined, targetLeaf));
    };
    input.click();
  }

  async attachBrowserFiles(
    files: readonly File[],
    surface?: string,
    targetLeaf = this.editor.leaf,
  ): Promise<void> {
    let budget = 30 * 1024 * 1024;
    for (const file of files.slice(0, 20)) {
      const isImage = file.type.startsWith("image/") || isSketch(file.name);
      const maxRead = isImage ? 25 * 1024 * 1024 : MOST_FILE_BYTES;
      if (file.size > maxRead || file.size > budget) {
        this.hooks.tell(say("Could not attach {name}", { name: file.name }));
        continue;
      }
      budget -= file.size;
      if (isSketch(file.name)) {
        const source = await file.text();
        if (this.editor.leaf === targetLeaf) this.putSketch(file.name, source, surface);
        continue;
      }
      const prepared = await prepareAttachment(file);
      await this.commitAttachment(targetLeaf, prepared, surface);
    }
  }

  private async pasteHostClipboardImage(): Promise<void> {
    const targetLeaf = this.editor.leaf;
    const picked = await this.host.readClipboardImage?.();
    if (!picked) return;
    const prepared = await prepareAttachment(picked);
    await this.commitAttachment(targetLeaf, prepared);
  }

  onDocumentPaste(event: ClipboardEvent): void {
    if (event.defaultPrevented || !this.editor.writable) return;
    const target = event.target;
    if (
      (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) &&
      !this.editor.root.contains(target)
    ) {
      return;
    }
    const files: File[] = [];
    const seen = new Set<string>();
    const add = (file: File | null) => {
      if (!file) return;
      const key = `${file.name}:${file.size}:${file.type}`;
      if (seen.has(key)) return;
      seen.add(key);
      files.push(file);
    };
    if (event.clipboardData?.files?.length) {
      for (const f of event.clipboardData.files) add(f);
    }
    if (event.clipboardData?.items?.length) {
      for (const item of event.clipboardData.items) {
        if (item.kind === "file") add(item.getAsFile());
      }
    }
    if (files.length) {
      event.preventDefault();
      void this.book.transfer(this.attachBrowserFiles(files));
      return;
    }
    const text = event.clipboardData?.getData("text/plain") ?? "";
    if (!text && this.host.readClipboardImage) {
      event.preventDefault();
      void this.book.transfer(this.pasteHostClipboardImage());
    }
  }

  private async commitAttachment(
    targetLeaf: string,
    prepared: PreparedAttachment,
    surface?: string,
  ): Promise<void> {
    if (!prepared.synced && !prepared.meta.localPath) {
      this.hooks.tell(say("Could not attach {name}", { name: prepared.meta.name }));
      return;
    }
    const { id, meta, data } = prepared;
    const here = this.editor.leaf === targetLeaf;
    if (targetLeaf.startsWith("page:") && !this.book.page(targetLeaf)) return;
    if (surface && !(here && this.editor.inks[surface])) return;
    this.book.files.keep({ id, name: meta.name, mime: meta.mime, size: meta.size, data });
    await this.place(targetLeaf, () => {
      if (here) {
        this.editor.insertAttachment(id, meta, surface);
        return;
      }
      const { text, ink, files } = this.book.body(targetLeaf);
      const line = `![](file:${id})`;
      this.book.edited(targetLeaf, {
        text: text.trim() ? `${text}\n${line}` : line,
        ink,
        files: { ...files, [id]: meta },
      });
    });
  }
}
