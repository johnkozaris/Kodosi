import { expect, test } from "bun:test";
import {
  cut,
  insert,
  insertBlock,
  parse,
  parseImportedMarkdown,
  print,
  setLineKind,
} from "./lines";
import { parseTable, printTable } from "./table";

const page = [
  "# Release Plan",
  "Finish the total",
  "- Bullet one",
  "  - Nested bullet",
  "1. First step",
  "[ ] Ask Leo",
  "[x] Fix it",
  "> Calm note",
  "---",
  "| Item | Status |",
  "| --- | --- |",
  "| Notes | Ready |",
  "```ts",
  "const x = 1;",
  "```",
  "![](ink:a1)",
  "![](file:f1)",
  "A thought",
].join("\n");

test("editing Markdown round-trips the original content", () => {
  expect(print(parse(page))).toBe(page);
  expect(print(parse(""))).toBe("");
});

test("a divider preserves the current line and gives the caret a text line", () => {
  for (const original of ["", "# Heading", "  7. List", "```ts\nlet n = 1;\n```"]) {
    const change = setLineKind(parse(original), 0, "hr");
    const expected = original ? `${original}\n---\n` : "---\n";
    expect(print(change.lines)).toBe(expected);
    expect(change.caret).toEqual({ line: original ? 2 : 1, at: 0 });
  }
});

test("pasting a block mid-line keeps trailing words outside the block after reopening", () => {
  for (const block of ["---", "| A |", "![](ink:x)", "![](file:y)", "```js\ncode\n```"]) {
    const edit = insert(parse("left 🖊right"), { line: 0, at: 5 }, `insert\n${block}`);
    const saved = print(edit.lines);
    expect(saved).toBe(`left insert\n${block}\n🖊right`);
    const again = parse(saved);
    expect(again[edit.caret.line]).toEqual({ kind: "text", text: "🖊right" });
    expect(edit.caret.at).toBe(0);
  }
});

test("a table added right below another stays a table of its own", () => {
  const table = "| a | b |\n| --- | --- |\n| 1 | 2 |";
  const below = parse(`${table}\n`);
  const apart = `${table}\n\n${table}\n`;
  expect(print(insertBlock(below, 3, ...parse(table)).lines)).toBe(apart);
  expect(print(insertBlock(parse(table), 2, ...parse(table)).lines)).toBe(apart);
  expect(print(insert(below, { line: 3, at: 0 }, table).lines)).toBe(apart);
  const rows = "| 3 | 4 |\n| 5 | 6 |";
  expect(print(insert(below, { line: 3, at: 0 }, rows).lines)).toBe(`${table}\n${rows}\n`);
});

test("editing a narrow header preserves wider rows and one-column tables", () => {
  const table = parseTable(["| Item |", "| --- |", "| Tea | 茶 | note |", "| Short |"]);
  table.headers[0] = "Drink";
  expect(parseTable(printTable(table))).toEqual({
    headers: ["Drink", "", ""],
    rows: [
      ["Tea", "茶", "note"],
      ["Short", "", ""],
    ],
  });
  const single = { headers: ["Only"], rows: [["Keep"]] };
  expect(parseTable(printTable(single))).toEqual(single);
});

test("markdown import strips frontmatter and extracts H1 title", () => {
  const imported = parseImportedMarkdown(
    "spec.md",
    "---\ntitle: ignored\n---\n\n# My Spec\n\n- First item\n- Second item\n",
  );
  expect(imported.title).toBe("My Spec");
  expect(imported.body).toBe("- First item\n- Second item");

  const fallback = parseImportedMarkdown("meeting-notes.md", "Hello world");
  expect(fallback.title).toBe("meeting-notes");
  expect(fallback.body).toBe("Hello world");
});

test("table cells preserve literal pipes and backslashes", () => {
  for (let width = 0; width <= 6; width++) {
    for (let mask = 0; mask < 1 << width; mask++) {
      const cell = Array.from({ length: width }, (_, i) => (mask & (1 << i) ? "|" : "\\")).join("");
      const original = {
        headers: ["A" + cell + "B", "Path\\Dir"],
        rows: [
          [cell, "keep"],
          ["x|y", "λ" + cell],
        ],
      };
      expect(parseTable(printTable(original))).toEqual(original);
    }
  }
});

test("cut preserves checkboxes, numbering and indentation", () => {
  const parsed = parse("- [ ] Review\n  - [x] Done\n  7. hello there");
  const after = cut(parsed, { line: 2, at: 1 }, { line: 2, at: 4 });
  expect(print(after.lines)).toBe("[ ] Review\n  [x] Done\n  7. ho there");
});
