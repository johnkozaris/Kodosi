import { expect, test } from "bun:test";
import { retyped, written } from "./inline";

test("a letter that shows is found behind marks and addresses, and words typed over it take nothing else away", () => {
  const line = "Buy **fresh cold** milk at [the shop](https://example.com/a) today";
  const shown = "Buy fresh cold milk at the shop today";
  expect(line.slice(written(line, shown.indexOf("milk")))).toBe(line.slice(line.indexOf("milk")));
  expect(line.slice(written(line, shown.indexOf(" today")))).toBe(" today");
  expect(written(line, 0)).toBe(0);
  expect(written(line, shown.length)).toBe(line.length);

  expect(retyped(line, shown)).toBe(line);
  const over = (old: string, typed: string) => retyped(line, shown.replace(old, typed));
  expect(over("milk", "tea")).toBe(line.replace("milk", "tea"));
  expect(over("cold", "c")).toBe(line.replace("fresh cold", "fresh c"));
  expect(over("fresh cold", "warm")).toBe(line.replace("**fresh cold**", "warm"));
  expect(over("the shop", "home")).toBe(line.replace("[the shop](https://example.com/a)", "home"));
  expect(over("cold milk", "bread")).toBe(line.replace("fresh cold** milk", "fresh bread**"));
  expect(over(" today", " today!")).toBe(`${line}!`);
});
