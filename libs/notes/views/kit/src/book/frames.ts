import {
  type Edit,
  MOST_EDIT_PARTS,
  MOST_FRAME_BYTES,
  type ToNotes,
  type ToView,
} from "@notes/contract";
import { betweenPair } from "./changes";

/** What fits into a frame beside its names, also when every letter takes three bytes. */
const PIECE = Math.floor((MOST_FRAME_BYTES - 1024) / 3);

/** An edit that is longer than one frame goes in pieces. One that is too long for all has no frames. */
export function framesOf(edit: Edit): readonly ToNotes[] | undefined {
  const whole: ToNotes = { type: "edit", ...edit };
  const json = JSON.stringify(whole);
  if (json.length <= PIECE) return [whole];
  const parts: string[] = [];
  for (let at = 0; at < json.length; at += parts.at(-1)!.length) {
    const end = at + PIECE;
    parts.push(json.slice(at, betweenPair(json, end) ? end - 1 : end));
  }
  const { view, leaf, seq, epoch } = edit;
  const total = parts.length;
  return total > MOST_EDIT_PARTS
    ? undefined
    : parts.map((part, index) => ({
        type: "editPart",
        view,
        leaf,
        seq,
        epoch,
        index,
        total,
        part,
      }));
}

/** Puts a long answer together from its pieces, which come in order. After a gap it counts for nothing. */
export class Answer {
  private id = 0;
  private parts: string[] = [];

  add({ id, index, total, part }: Extract<ToView, { type: "part" }>): ToView | undefined {
    if (index === 0) [this.id, this.parts] = [id, []];
    if (id !== this.id || index !== this.parts.length) return undefined;
    if (this.parts.push(part) < total) return undefined;
    const whole = this.parts.join("");
    this.parts = [];
    return JSON.parse(whole);
  }
}
