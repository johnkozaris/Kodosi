import { cssColor, cssString } from "@documents/client";
import { type Kept, pasted, schemaOf, shown, tagged } from "@documents/text";
import type { DOMOutputSpec, MarkSpec, NodeSpec, Node as ProseNode } from "prosemirror-model";
import file from "../../../crates/docx/schema.json";
import { MOST_SPAN } from "./generated/writable";
import { cssAlign } from "./styles";

const ALIGNS = new Set([
  "left",
  "start",
  "center",
  "right",
  "end",
  "both",
  "distribute",
  "mediumKashida",
  "highKashida",
  "lowKashida",
  "thaiDistribute",
  "numTab",
]);
const SINGLE_LINE = 1.2;
const HIGHLIGHTS: Readonly<Record<string, string>> = {
  yellow: "#ffff00",
  green: "#00ff00",
  cyan: "#00ffff",
  magenta: "#ff00ff",
  blue: "#0000ff",
  red: "#ff0000",
  darkBlue: "#000080",
  darkCyan: "#008080",
  darkGreen: "#008000",
  darkMagenta: "#800080",
  darkRed: "#800000",
  darkYellow: "#808000",
  darkGray: "#808080",
  lightGray: "#c0c0c0",
  black: "#000000",
  white: "#ffffff",
};

const whole = (value: string) => /^\d+$/.test(value);
const signed = (value: string) => /^-?\d+$/.test(value);

const PARAGRAPH: Kept = {
  style: { data: "data-style", fits: Boolean },
  align: {
    data: "data-align",
    fits: (value) => ALIGNS.has(value),
    css: (value) => `text-align:${cssAlign(value)}`,
  },
  numId: { data: "data-list", fits: whole },
  ilvl: { data: "data-level", fits: whole },
  line: {
    data: "data-line",
    fits: signed,
    css: (value) =>
      Number(value) > 0 ? `line-height:${(Number(value) / 240) * SINGLE_LINE}` : undefined,
  },
  indent: {
    data: "data-indent",
    fits: signed,
    css: (value) => `margin-left:${Number(value) / 20}pt`,
  },
};

const RUN: Kept = {
  color: {
    data: "data-color",
    fits: (value) => /^[\da-f]{6}$/i.test(value),
    css: (value) => cssColor(value) && `color:${cssColor(value)}`,
  },
  size: { data: "data-size", fits: whole, css: (value) => `font-size:${Number(value) / 2}pt` },
  font: { data: "data-font", fits: Boolean, css: (value) => `font-family:${cssString(value)}` },
  highlight: {
    data: "data-highlight",
    fits: (value) => Object.hasOwn(HIGHLIGHTS, value),
    css: (value) =>
      Object.hasOwn(HIGHLIGHTS, value) ? `background:${HIGHLIGHTS[value]}` : undefined,
  },
};

export function cellSpan(value: unknown): number {
  const span = Number(value);
  return Number.isInteger(span) && span > 0 ? Math.min(span, MOST_SPAN) : 1;
}

function pixels(element: HTMLElement, name: string): number | null {
  const value = Number(element.getAttribute(name));
  return Number.isFinite(value) && value > 0 ? value : null;
}

/** What the editor does not understand: the page shows its words and names the piece of the file. */
function piece(tag: string): NodeSpec {
  return {
    leafText: ({ attrs }) => attrs.text,
    parseDOM: [
      {
        tag: `${tag}[data-opaque]`,
        getAttrs: (element) => ({ raw: element.dataset.raw ?? null, text: element.textContent }),
      },
    ],
    toDOM: ({ attrs }) => {
      const breaks = tag === "span" && attrs.text.includes("\f") ? { "data-page-break": "" } : {};
      return [tag, { "data-opaque": "", "data-raw": attrs.raw, ...breaks }, attrs.text];
    },
  };
}

export function picture({ attrs }: ProseNode): DOMOutputSpec {
  const { asset, raw, width, height } = attrs;
  return ["img", { "data-asset": asset, "data-raw": raw, width, height }];
}

function authored(tag: string): MarkSpec {
  return { parseDOM: [{ tag }], toDOM: ({ attrs }) => [tag, { title: attrs.author }, 0] };
}

export const schema = schemaOf(
  file,
  {
    paragraph: {
      parseDOM: [{ tag: "p", getAttrs: (element) => pasted(element, PARAGRAPH) }],
      toDOM: ({ attrs }) => {
        const inserted = attrs.inserted ? { "data-inserted": "" } : {};
        const deleted = attrs.deleted ? { "data-deleted": "" } : {};
        return ["p", { ...shown(attrs, PARAGRAPH), ...inserted, ...deleted }, 0];
      },
    },
    table: {
      isolating: true,
      parseDOM: [{ tag: "table" }],
      toDOM: () => ["table", ["tbody", 0]],
    },
    tableRow: { parseDOM: [{ tag: "tr" }], toDOM: () => ["tr", 0] },
    tableCell: {
      isolating: true,
      parseDOM: [
        { tag: "td", getAttrs: (cell) => ({ span: cellSpan(cell.getAttribute("colspan")) }) },
      ],
      toDOM: ({ attrs }) => ["td", { colspan: attrs.span }, 0],
    },
    opaque: piece("div"),
    hardBreak: { leafText: () => "\n", parseDOM: [{ tag: "br" }], toDOM: () => ["br"] },
    pageBreak: {
      selectable: false,
      parseDOM: [{ tag: "span[data-page-break]:not([data-opaque])" }],
      toDOM: () => ["span", { "data-page-break": "" }],
    },
    tab: {
      leafText: () => "\t",
      parseDOM: [{ tag: "span[data-tab]" }],
      toDOM: () => ["span", { "data-tab": "" }, "\t"],
    },
    image: {
      parseDOM: [
        {
          tag: "img[data-asset]",
          getAttrs: (element) => ({
            asset: element.dataset.asset,
            width: pixels(element, "width"),
            height: pixels(element, "height"),
            raw: element.dataset.raw ?? null,
          }),
        },
      ],
      toDOM: picture,
    },
    inlineOpaque: piece("span"),
  },
  {
    run: { toDOM: () => ["span", 0] },
    bold: tagged("strong", "b"),
    italic: tagged("em", "i"),
    underline: tagged("u"),
    strike: tagged("s"),
    superscript: tagged("sup"),
    subscript: tagged("sub"),
    textStyle: {
      parseDOM: [{ tag: "span[data-look]", getAttrs: (element) => pasted(element, RUN) }],
      toDOM: ({ attrs }) => ["span", { "data-look": "", ...shown(attrs, RUN) }, 0],
    },
    link: {
      parseDOM: [
        { tag: "a[data-link][data-href]", getAttrs: (link) => ({ href: link.dataset.href }) },
      ],
      toDOM: ({ attrs: { href } }) => ["a", { "data-link": "", "data-href": href, title: href }, 0],
    },
    insertion: authored("ins"),
    deletion: authored("del"),
  },
);
