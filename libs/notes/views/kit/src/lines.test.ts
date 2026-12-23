import { expect, test } from "bun:test";
import { cut, insert, insertBlock, parse, print, setLineKind } from "./lines";
import { parseTable, printTable } from "./table";

test("a page is written as it was read", () => {
  const page = [
    "# Release Plan",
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
  expect(print(parse(page))).toBe(page);
  expect(print(parse(""))).toBe("");
});

test("what comes onto a page leaves the words around it as they are", () => {
  for (const original of ["", "# Heading", "  7. List", "```ts\nlet n = 1;\n```"]) {
    const { lines, caret } = setLineKind(parse(original), 0, "hr");
    expect(print(lines)).toBe(original ? `${original}\n---\n` : "---\n");
    expect(caret).toEqual({ line: original ? 2 : 1, at: 0 });
  }
  for (const block of ["---", "| A |", "![](ink:x)", "![](file:y)", "```js\ncode\n```"]) {
    const { lines, caret } = insert(parse("left 🖊right"), { line: 0, at: 5 }, `insert\n${block}`);
    expect(print(lines)).toBe(`left insert\n${block}\n🖊right`);
    expect(parse(print(lines))[caret.line]).toEqual({ kind: "text", text: "🖊right" });
  }
  // Two tables that touch would be read as one.
  const table = "| a | b |\n| --- | --- |\n| 1 | 2 |";
  const apart = `${table}\n\n${table}\n`;
  expect(print(insertBlock(parse(table), 2, ...parse(table)).lines)).toBe(apart);
  expect(print(insert(parse(`${table}\n`), { line: 3, at: 0 }, table).lines)).toBe(apart);
  const list = parse("- [ ] Review\n  - [x] Done\n  7. hello there");
  const { lines } = cut(list, { line: 2, at: 1 }, { line: 2, at: 4 });
  expect(print(lines)).toBe("[ ] Review\n  [x] Done\n  7. ho there");
});

test("a table keeps every cell, whatever stands in it", () => {
  for (const cell of ["|", "\\", "||", "\\\\", "\\|", "|\\", "\\|\\", "λ|\\|"]) {
    const table = {
      headers: [`A${cell}B`, "Path\\Dir"],
      rows: [
        [cell, "keep"],
        ["x|y", cell],
      ],
    };
    expect(parseTable(printTable(table))).toEqual(table);
  }
  // Rows can be wider than the header.
  const uneven = parseTable(["| Item |", "| --- |", "| Tea | 茶 | note |", "| Short |"]);
  expect(parseTable(printTable(uneven))).toEqual({
    headers: ["Item", "", ""],
    rows: [
      ["Tea", "茶", "note"],
      ["Short", "", ""],
    ],
  });
});
