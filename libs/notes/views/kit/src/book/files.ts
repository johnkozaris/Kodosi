import type { Changes } from "@notes/contract";
import { Waits } from "../time";

export interface LoadedFile {
  readonly id: string;
  readonly name: string;
  readonly mime: string;
  readonly size: number;
  readonly data: string;
}

const MOST_LETTERS = 4 * 1024 * 1024;
const PATIENCE = 4000;

/**
 * What is in the attachments. The notebook lets go of it with the last page that shows them, so what
 * the person takes off a page stays here, and goes along when they put it back.
 */
export class Files {
  private readonly files = new Map<string, LoadedFile>();
  private readonly taken = new Set<string>();
  private readonly waits = new Waits();
  private letters = 0;
  private readonly ask: (id: string) => void;

  constructor(ask: (id: string) => void) {
    this.ask = ask;
  }

  get(id: string): LoadedFile | undefined {
    const file = this.files.get(id);
    if (!file) this.ask(id);
    return file;
  }

  keep(file: LoadedFile): void {
    this.forget(file.id);
    if (file.data) {
      this.files.set(file.id, file);
      this.letters += file.data.length;
      for (const id of this.files.keys()) {
        if (this.letters <= MOST_LETTERS) break;
        if (id !== file.id && !this.taken.has(id)) this.forget(id);
      }
    }
    this.waits.tell(file.id, true);
  }

  forget(id: string): void {
    this.letters -= this.files.get(id)?.data.length ?? 0;
    this.files.delete(id);
  }

  /** Keeps these until the view ends. Says no when the notebook does not answer. */
  async take(ids: readonly string[]): Promise<boolean> {
    const answers = ids.map((id) => {
      this.taken.add(id);
      return this.get(id) ? true : this.waits.for(id, PATIENCE);
    });
    return !(await Promise.all(answers)).includes(undefined);
  }

  /** What an edit has to carry, because the notebook may not have it. */
  along(files: Changes["files"]): { bytes?: Record<string, string> } {
    const bytes: Record<string, string> = {};
    for (const [id, meta] of Object.entries(files ?? {})) {
      const file = this.files.get(id);
      if (!meta) void this.take([id]);
      else if (file) bytes[id] = file.data;
    }
    return Object.keys(bytes).length ? { bytes } : {};
  }
}
