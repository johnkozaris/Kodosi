export interface Page {
  id: string;
  width: number;
  height: number;
  rotation: number;
}

/** Left, bottom, right and top in the units of the page. */
export type Rect = [number, number, number, number];

export interface Note {
  page: string;
  kind: string;
  rect: Rect;
  text: string;
  color?: string;
  author: string;
}

export interface Snapshot {
  asset: string;
  pages: Page[];
  /** Files are attached, which a redaction removes. */
  attached: boolean;
  notes: Record<string, Note>;
  fields: Record<string, string>;
}

/** Where someone is in the file. */
export interface Place {
  page?: string;
  note?: string;
}

type PageWork =
  | { kind: "order"; pages: string[] }
  | { kind: "rotate"; page: string; degrees: number }
  | { kind: "remove"; page: string }
  | { kind: "redact"; page: string; rects: Rect[] };

export type Change =
  | { kind: "note"; id: string; note: Note | null }
  | { kind: "field"; name: string; value: string | null }
  | { kind: "work"; work: PageWork }
  | { kind: "worked"; work: PageWork; asset: string; pages: Page[]; attached: boolean }
  | { kind: "base"; asset: string; pages: Page[]; attached: boolean };

/** Puts a change in the file as this page knows it. Says whether it gave the file other bytes. */
export function changeFile(file: Snapshot, change: Change): boolean {
  switch (change.kind) {
    case "note":
      if (change.note) file.notes[change.id] = change.note;
      else delete file.notes[change.id];
      return false;
    case "field":
      file.fields[change.name] = change.value ?? "";
      return false;
    case "worked":
    case "base":
      file.asset = change.asset;
      file.pages = change.pages;
      file.attached = change.attached;
      return true;
    case "work":
      return false;
  }
}

/** What someone wrote in these changes. */
export function wordsOf(changes: readonly Change[]): string {
  return changes
    .flatMap((change) => {
      if (change.kind === "note") return change.note?.text || [];
      return change.kind === "field" ? change.value || [] : [];
    })
    .join("\n");
}

export function meets([left, bottom, right, top]: Rect, others: readonly Rect[]): boolean {
  return others.some(([x, y, maxX, maxY]) => left < maxX && bottom < maxY && right > x && top > y);
}
