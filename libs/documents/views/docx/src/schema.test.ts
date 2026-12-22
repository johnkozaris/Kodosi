import { expect, test } from "bun:test";
import type { Attrs, TagParseRule } from "prosemirror-model";
import { schema } from "./schema";
import { styleSheet } from "./styles";

const { paragraph } = schema.nodes;
const { textStyle } = schema.marks;

function pasted(rules: readonly object[] | undefined, attrs: Record<string, string>): Attrs | null {
  const rule = rules?.[0] as TagParseRule;
  const element = { getAttribute: (name: string) => attrs[name] ?? null } as HTMLElement;
  return rule.getAttrs?.(element) || null;
}

function runStyle(attrs: Attrs): string {
  const [, shown] = textStyle.spec.toDOM?.(textStyle.create(attrs), true) as [
    string,
    { style: string },
  ];
  return shown.style;
}

test("the colour and font of a run cannot add CSS of their own", () => {
  expect(runStyle({ color: "C00000", size: "24", font: "Times New Roman" })).toBe(
    'color:#C00000;font-size:12pt;font-family:"Times New Roman"',
  );
  expect(runStyle({ color: "red;display:none", font: 'Arial\n;display:none;x:"' })).toBe(
    'font-family:"Arial ;display:none;x:\\""',
  );
});

test("the colour and font of a style cannot add CSS rules", () => {
  const sheet = styleSheet({
    styles: {
      defaults: { color: "000}body{display:none", font: 'x"}body{display:none}' },
      defaultParagraph: null,
      styles: {},
    },
    numbering: null,
    page: null,
  });
  expect(sheet.split("\n").slice(1)).toEqual([
    '.docx-page .docx-text{font-family:"x\\"}body{display:none}",sans-serif}',
    '.docx-page p{font-family:"x\\"}body{display:none}",sans-serif}',
  ]);
});

test("pasted HTML gives the file only values in the forms that it allows", () => {
  const { parseDOM } = paragraph.spec;
  const odd = {
    id: "b1",
    props: "p1",
    style: "text-align:center",
    "data-align": "middle",
    "data-list": "1;2",
    "data-line": "1.5",
    "data-indent": "wide",
  };
  expect(paragraph.create(pasted(parseDOM, odd)).attrs).toEqual(paragraph.create().attrs);
  expect(paragraph.create(pasted(parseDOM, { "data-align": "center" })).attrs.align).toBe("center");

  const look = textStyle.spec.parseDOM;
  const oddLook = {
    color: "red",
    "data-color": "red;x",
    "data-size": "big",
    "data-highlight": "constructor",
  };
  expect(textStyle.create(pasted(look, oddLook)).attrs).toEqual(textStyle.create().attrs);
  const copied = { "data-color": "C00000", "data-size": "24", "data-highlight": "yellow" };
  expect(textStyle.create(pasted(look, copied)).attrs).toEqual({
    color: "C00000",
    size: "24",
    font: null,
    highlight: "yellow",
  });
});
