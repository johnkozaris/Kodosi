import type { Node as ProseNode } from "prosemirror-model";
import {
  BULLET_GAP,
  cssFont,
  DEFAULT_FONT,
  DEFAULT_POINTS,
  indentOf,
  type Level,
  LINE_HEIGHT,
  type Link,
  PIXELS_PER_POINT,
  POINTS_PER_SIZE_UNIT,
  styleOf,
  type TextLook,
  type TextStyle,
} from "./text";

/** The room between the edge of a shape and its words. */
export const TEXT_INSET = 9;

interface Piece {
  text: string;
  x: number;
  width: number;
  font: string;
  color: string | null;
  underline: boolean;
  link: Link | null;
}

export interface Line {
  baseline: number;
  height: number;
  pieces: Piece[];
}

interface TextWord extends Piece {
  height: number;
}

export interface Measure {
  width(font: string, text: string): number;
  face(font: string): string;
}

const IDEOGRAPHIC = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]/u;
const NEVER_STARTS =
  "、。，．・：；？！ー々〻ゝゞヽヾぁぃぅぇぉっゃゅょゎゕゖァィゥェォッャュョヮヵヶ」』）〕】〉》〟’”…‥";
const NEVER_ENDS = "「『（〔【〈《〝‘“";

function breakable(text: string): string[] {
  const pieces: string[] = [];
  for (const word of text.match(/\S+\s*|\s+/g) ?? []) {
    let piece = "";
    let before = "";
    for (const character of word) {
      if (
        piece !== "" &&
        (IDEOGRAPHIC.test(character) || IDEOGRAPHIC.test(before)) &&
        !/\s/u.test(character) &&
        !NEVER_STARTS.includes(character) &&
        !NEVER_ENDS.includes(before)
      ) {
        pieces.push(piece);
        piece = "";
      }
      piece += character;
      before = character;
    }
    pieces.push(piece);
  }
  return pieces;
}

function wordsOf(
  paragraph: ProseNode,
  level: Level,
  scale: number,
  measure: Measure,
): TextWord[][] {
  const lines: TextWord[][] = [[]];
  const push = (text: string, style: TextStyle) => {
    const font = cssFont({ ...style, font: measure.face(style.font) });
    for (const word of breakable(text)) {
      lines.at(-1)?.push({
        text: word,
        x: 0,
        width: measure.width(font, word),
        font,
        color: style.color,
        underline: style.underline,
        link: style.link,
        height: style.points * PIXELS_PER_POINT,
      });
    }
  };
  paragraph.forEach((node) => {
    if (node.type.name === "hardBreak") lines.push([]);
    else if (node.isText) push(node.text ?? "", styleOf(node.marks, level, scale));
    else push(String(node.attrs.text ?? ""), styleOf(node.marks, level, scale));
  });
  return lines;
}

function wrapped(words: TextWord[], width: number): TextWord[][] {
  const lines: TextWord[][] = [[]];
  let used = 0;
  for (const word of words) {
    if (used + word.width > width && (lines.at(-1)?.length ?? 0) > 0) {
      lines.push([]);
      used = 0;
    }
    lines.at(-1)?.push(word);
    used += word.width;
  }
  return lines;
}

export function layOut(
  tree: ProseNode,
  width: number,
  height: number,
  look: TextLook | null,
  measure: Measure,
): Line[] {
  const out: Line[] = [];
  const scale = look?.scale ?? 1;
  let top = 0;
  tree.forEach((paragraph) => {
    const number = Number(paragraph.attrs.level);
    const level = look?.levels[number] ?? {};
    const indent = indentOf(level, number);
    const bullet = paragraph.attrs.bullet === true || level.bullet === true;
    const start = indent + (bullet && level.margin === undefined ? BULLET_GAP : 0);
    const room = Math.max(1, width - start);
    let first = true;
    for (const part of wordsOf(paragraph, level, scale, measure)) {
      for (const words of wrapped(part, room)) {
        const lineHeight = Math.max(
          (level.size ? Number(level.size) * POINTS_PER_SIZE_UNIT * scale : DEFAULT_POINTS) *
            PIXELS_PER_POINT,
          ...words.map((word) => word.height),
        );
        const used = words.reduce((sum, word) => sum + word.width, 0);
        const free = room - used;
        const align = paragraph.attrs.align ?? level.align;
        let x = start + (align === "ctr" ? free / 2 : align === "r" ? free : 0);
        const pieces: Piece[] = [];
        if (first && bullet) {
          pieces.push({
            text: "•",
            x: Math.max(0, indent - BULLET_GAP),
            width: BULLET_GAP,
            font: words[0]?.font ?? `${DEFAULT_POINTS}px ${measure.face(DEFAULT_FONT)}`,
            color: words[0]?.color ?? null,
            underline: false,
            link: null,
          });
        }
        for (const word of words) {
          pieces.push({ ...word, x });
          x += word.width;
        }
        out.push({ baseline: top + lineHeight, height: lineHeight, pieces });
        top += lineHeight * LINE_HEIGHT;
        first = false;
      }
    }
  });
  const free = Math.max(0, height - top);
  const shift = look?.anchor === "ctr" ? free / 2 : look?.anchor === "b" ? free : 0;
  return out.map((line) => ({ ...line, baseline: line.baseline + shift }));
}
