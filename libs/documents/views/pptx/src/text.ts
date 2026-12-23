import { cssColor, cssString } from "@documents/client";
import { type Kept, pasted, schemaOf, shown, tagged } from "@documents/text";
import { say } from "@documents/words";
import type { Mark } from "prosemirror-model";
import file from "../../../crates/pptx/schema.json";
import { pixels } from "./deck";

export const POINTS_PER_SIZE_UNIT = 0.01;
export const PIXELS_PER_POINT = 96 / 72;
export const DEFAULT_POINTS = 18;
export const LINE_HEIGHT = 1.2;
const INDENT_PIXELS = 24;
export const BULLET_GAP = 16;
export const DEFAULT_FONT = "Calibri";
const SCHEME_NAMES: Record<string, string> = { bg1: "lt1", tx1: "dk1", bg2: "lt2", tx2: "dk2" };

export type Theme = Record<string, string>;

export interface Level {
  size?: string;
  bold?: boolean;
  italic?: boolean;
  color?: string;
  font?: string;
  align?: string;
  bullet?: boolean;
  margin?: number;
}

export interface TextLook {
  levels: Level[];
  anchor: string | null;
  scale: number | null;
}

export interface Link {
  href?: string | null;
  slide?: string | null;
  jump?: string | null;
}

export interface TextStyle {
  bold: boolean;
  italic: boolean;
  underline: boolean;
  color: string | null;
  points: number;
  font: string;
  link: Link | null;
}

function own(names: Record<string, string> | null | undefined, name: string): string | undefined {
  return names && Object.hasOwn(names, name) ? names[name] : undefined;
}

export function colorIn(
  theme: Theme | null | undefined,
  value: string | null | undefined,
): string | undefined {
  if (!value?.startsWith("scheme:")) return cssColor(value);
  const name = value.slice("scheme:".length);
  return cssColor(own(theme, own(SCHEME_NAMES, name) ?? name));
}

export function familyIn(theme: Theme | null | undefined, font: string): string {
  return `${cssString(own(theme, font) ?? font)}, Carlito, sans-serif`;
}

export function styleOf(marks: readonly Mark[], level: Level = {}, scale = 1): TextStyle {
  const style = marks.find((mark) => mark.type.name === "textStyle")?.attrs;
  const has = (name: string) => marks.some((mark) => mark.type.name === name);
  const link = (marks.find((mark) => mark.type.name === "link")?.attrs as Link | undefined) ?? null;
  const size = Number(style?.size ?? level.size ?? 0);
  return {
    bold: has("bold") || level.bold === true,
    italic: has("italic") || level.italic === true,
    underline: has("underline") || link !== null,
    color: (style?.color as string | null) ?? (link ? "scheme:hlink" : null) ?? level.color ?? null,
    points: (size ? size * POINTS_PER_SIZE_UNIT : DEFAULT_POINTS) * scale,
    font: (style?.font as string | null) ?? level.font ?? DEFAULT_FONT,
    link,
  };
}

export function cssFont(style: TextStyle): string {
  const pixels = style.points * PIXELS_PER_POINT;
  return `${style.italic ? "italic " : ""}${style.bold ? "bold " : ""}${pixels}px ${style.font}`;
}

function alignOf(align: string): string {
  return { ctr: "center", r: "right", just: "justify" }[align] ?? "left";
}

const RUN: Kept = {
  color: {
    data: "data-color",
    fits: (value) => /^([\da-f]{6}|scheme:[\da-z]+)$/i.test(value),
    css: (value) => {
      const color = colorIn(null, value);
      return color && `color:${color}`;
    },
  },
  size: {
    data: "data-size",
    fits: (value) => /^\d+$/.test(value),
    css: (value) => `font-size:${Number(value) * POINTS_PER_SIZE_UNIT * PIXELS_PER_POINT}px`,
  },
  font: {
    data: "data-font",
    fits: Boolean,
    css: (value) => (value.startsWith("+") ? undefined : `font-family:${familyIn(null, value)}`),
  },
};

export const schema = schemaOf(
  file,
  {
    paragraph: {
      toDOM: ({ attrs: { level, align } }) => [
        "p",
        { "data-level": level, ...(align ? { style: `text-align:${alignOf(align)}` } : {}) },
        0,
      ],
    },
    hardBreak: { leafText: () => "\n", parseDOM: [{ tag: "br" }], toDOM: () => ["br"] },
    inlineOpaque: {
      leafText: ({ attrs }) => attrs.text,
      toDOM: ({ attrs }) => ["span", attrs.text],
    },
  },
  {
    run: { toDOM: () => ["span", 0] },
    bold: tagged("strong", "b"),
    italic: tagged("em", "i"),
    underline: tagged("u"),
    link: { toDOM: ({ attrs }) => ["a", { "data-link": "", title: linkTitle(attrs) }, 0] },
    textStyle: {
      parseDOM: [{ tag: "span[data-look]", getAttrs: (element) => pasted(element, RUN) }],
      toDOM: ({ attrs }) => ["span", { "data-look": "", ...shown(attrs, RUN) }, 0],
    },
  },
);

/** How far a level stands from the edge, in pixels. */
export function indentOf(level: Level, number: number): number {
  return level.margin === undefined ? number * INDENT_PIXELS : pixels(level.margin);
}

export function linkTitle(link: Link): string {
  if (link.href) return link.href;
  if (link.slide) return say("Another slide");
  return (
    {
      nextslide: say("Next slide"),
      previousslide: say("Previous slide"),
      firstslide: say("First slide"),
      lastslide: say("Last slide"),
    }[link.jump ?? ""] ?? ""
  );
}

export function levelRules(look: TextLook | null, theme: Theme | null): string {
  const scale = look?.scale ?? 1;
  return (look?.levels ?? [])
    .map((level, index) => {
      const style = styleOf([], level, scale);
      const margin = indentOf(level, index);
      const rules = [
        `font:${cssFont({ ...style, font: familyIn(theme, style.font) })}`,
        `line-height:${LINE_HEIGHT}`,
        `margin:0 0 0 ${margin}px`,
        `text-align:${alignOf(level.align ?? "l")}`,
        `color:${colorIn(theme, style.color) ?? "inherit"}`,
      ];
      const selector = `.slides-text p[data-level="${index}"]`;
      const bullet = level.bullet
        ? `${selector}::before{content:"•";position:absolute;margin-left:-${BULLET_GAP}px;}`
        : "";
      return `${selector}{${rules.join(";")}}${bullet}`;
    })
    .join("\n");
}
