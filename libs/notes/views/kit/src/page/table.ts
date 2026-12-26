import { say } from "@notes/words";
import { composingKey, iconButton, make } from "../dom";
import type { IconName } from "../signs";
import { hasMore } from "./caret";
import { TABLE_RULE } from "./lines";

function splitCells(line: string): string[] {
  const cells: string[] = [];
  let cell = "";
  // A sign after a backslash stands for itself. Any other | ends a cell.
  for (const sign of line
    .trim()
    .replace(/^\|/, "")
    .match(/\\[\\|]|[^]/g) ?? []) {
    if (sign === "|") {
      cells.push(cell.trim());
      cell = "";
    } else cell += sign.slice(-1);
  }
  if (cell || !cells.length) cells.push(cell.trim());
  return cells;
}

/** The cells of a table, as many in each row. The first row is its heading, and there is one more. */
export function parseTable(lines: readonly string[]): string[][] {
  const ruled = TABLE_RULE.test(lines[1] ?? "");
  const rows = lines.filter((_, at) => at !== 1 || !ruled).map(splitCells);
  while (rows.length < 2) rows.push([]);
  const width = Math.max(...rows.map((row) => row.length));
  for (const row of rows) while (row.length < width) row.push("");
  return rows;
}

export function printTable(rows: readonly (readonly string[])[]): string[] {
  const print = (row: readonly string[]) => {
    const cells = row.map((cell) => cell.replaceAll("\n", " ").replace(/[\\|]/g, "\\$&").trim());
    return `| ${cells.join(" | ")} |`;
  };
  const [heading = [], ...others] = rows;
  return [print(heading), print(heading.map(() => "---")), ...others.map(print)];
}

interface TableHooks {
  onChange(lines: string[], structure: boolean): void;
  onRemove(): void;
  onExit(direction: -1 | 1): void;
}

export function renderTableBlock(
  lines: readonly string[],
  editable: boolean,
  hooks: TableHooks,
): HTMLElement {
  const rows = parseTable(lines);
  const table = make("table", "md-table");

  const focus = (r: number, c: number) => table.rows[r]?.cells[c]?.focus();
  const change = (r: number, c: number) => {
    hooks.onChange(printTable(rows), true);
    draw();
    focus(r, c);
  };
  const addRow = (c: number) => {
    rows.push(rows[0]!.map(() => ""));
    change(rows.length - 1, c);
  };

  const onKey = (event: KeyboardEvent, r: number, c: number) => {
    if (composingKey(event)) return;
    const width = rows[0]!.length;
    if (event.key === "Tab") {
      const next = r * width + c + (event.shiftKey ? -1 : 1);
      if (next < 0) hooks.onExit(-1);
      else if (next >= rows.length * width) addRow(0);
      else focus(Math.floor(next / width), next % width);
    } else if (event.key === "Enter" && !event.shiftKey) {
      if (r + 1 < rows.length) focus(r + 1, c);
      else addRow(c);
    } else if (!event.shiftKey && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
      const by = event.key === "ArrowUp" ? -1 : 1;
      if (hasMore(table.rows[r]!.cells[c]!, by)) return;
      if (rows[r + by]) focus(r + by, c);
      else hooks.onExit(by);
    } else return;
    event.preventDefault();
  };

  const draw = () => {
    const parts = [document.createElement("thead"), document.createElement("tbody")] as const;
    rows.forEach((row, r) => {
      const line = parts[r ? 1 : 0].insertRow();
      row.forEach((text, c) => {
        const cell = document.createElement(r ? "td" : "th");
        cell.textContent = text;
        line.append(cell);
        if (!editable) return;
        cell.contentEditable = "plaintext-only";
        cell.addEventListener("input", () => {
          row[c] = (cell.textContent ?? "").replaceAll("\n", " ");
          hooks.onChange(printTable(rows), false);
        });
        cell.addEventListener("keydown", (event) => onKey(event, r, c));
      });
    });
    table.replaceChildren(...parts);
  };
  draw();

  const wrap = make("div", "table-wrap");
  wrap.dataset.kind = "table-block";
  const scroll = make("div", "table-scroll");
  scroll.append(table);
  wrap.append(scroll);
  if (!editable) return wrap;

  const act = (look: string, icon: IconName, name: string, words: string, run: () => void) => {
    const key = iconButton(`table-btn ${look}`.trim(), icon, name);
    key.append(words);
    key.addEventListener("click", run);
    return key;
  };
  const actions = make("div", "table-actions");
  actions.append(
    act("", "plus", say("Add row"), say("Row"), () => addRow(0)),
    act("", "plus", say("Add column"), say("Column"), () => {
      for (const row of rows) row.push("");
      change(0, rows[0]!.length - 1);
    }),
    act("subtle", "divider", say("Remove last row"), say("Row"), () => {
      if (rows.length < 3) return;
      rows.pop();
      change(-1, -1);
    }),
    act("subtle", "divider", say("Remove last column"), say("Column"), () => {
      if (rows[0]!.length < 2) return;
      for (const row of rows) row.pop();
      change(-1, -1);
    }),
    act("danger", "trash", say("Remove table"), "", hooks.onRemove),
  );
  wrap.append(actions);
  return wrap;
}
