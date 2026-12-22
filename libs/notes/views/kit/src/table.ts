import { say } from "@notes/words";
import { composingKey, iconButton, make } from "./dom";

export interface TableModel {
  headers: string[];
  rows: string[][];
}

const SEPARATOR = /^\s*\|(?:\s*:?-{2,}:?\s*\|)+\s*$/;

function splitCells(raw: string): string[] {
  const trimmed = raw.trim();
  const cells: string[] = [];
  let cur = "";
  for (let i = trimmed.startsWith("|") ? 1 : 0; i < trimmed.length; i += 1) {
    const ch = trimmed[i] ?? "";
    if (ch === "\\" && i + 1 < trimmed.length) {
      const next = trimmed[i + 1] ?? "";
      if (next === "|" || next === "\\") {
        cur += next;
        i += 1;
        continue;
      }
    }
    if (ch === "|") {
      cells.push(cur.trim());
      cur = "";
    } else {
      cur += ch;
    }
  }
  if (cur || !cells.length) cells.push(cur.trim());
  return cells;
}

export function parseTable(rawLines: readonly string[]): TableModel {
  const headers = splitCells(rawLines[0] ?? "| | |");
  const start = rawLines[1] && SEPARATOR.test(rawLines[1]) ? 2 : 1;
  const rows = rawLines.slice(start).map(splitCells);
  if (!rows.length) rows.push([]);
  const width = rows.reduce((cols, row) => Math.max(cols, row.length), headers.length);
  for (const cells of [headers, ...rows]) while (cells.length < width) cells.push("");
  return { headers, rows };
}

function escapeCell(value: string): string {
  return value.replaceAll("\n", " ").replaceAll("\\", "\\\\").replaceAll("|", "\\|").trim();
}

export function printTable(model: TableModel): string[] {
  const row = (cells: string[]) => `| ${cells.map(escapeCell).join(" | ")} |`;
  return [row(model.headers), row(model.headers.map(() => "---")), ...model.rows.map(row)];
}

export function defaultTableLines(): string[] {
  return printTable({
    headers: ["", "", ""],
    rows: [
      ["", "", ""],
      ["", "", ""],
    ],
  });
}

interface TableHooks {
  onChange(lines: string[], structure: boolean): void;
  onRemove(): void;
  onExit(direction: -1 | 1): void;
}

export function renderTableBlock(
  rawLines: readonly string[],
  editable: boolean,
  hooks: TableHooks,
): HTMLElement {
  const model = parseTable(rawLines);
  const wrap = make("div", "table-wrap");
  wrap.dataset.kind = "table-block";

  const scroll = make("div", "table-scroll");
  const table = document.createElement("table");
  table.className = "md-table";

  const update = () => {
    hooks.onChange(printTable(model), true);
    rebuild();
  };

  const focusCell = (r: number, c: number) => {
    requestAnimationFrame(() => {
      const target = table.querySelector<HTMLElement>(`[data-r="${r}"][data-c="${c}"]`);
      target?.focus();
    });
  };

  const appendRow = (column: number) => {
    model.rows.push(model.headers.map(() => ""));
    update();
    focusCell(model.rows.length - 1, column);
  };

  const makeCell = (
    tag: "th" | "td",
    r: number,
    c: number,
    value: string,
  ): HTMLTableCellElement => {
    const cell = document.createElement(tag);
    cell.dataset.r = String(r);
    cell.dataset.c = String(c);
    cell.textContent = value;
    if (editable) {
      cell.contentEditable = "plaintext-only";
      cell.addEventListener("input", () => {
        const text = (cell.textContent ?? "").replaceAll("\n", " ");
        if (r === -1) model.headers[c] = text;
        else {
          const row = model.rows[r];
          if (row) row[c] = text;
        }
        hooks.onChange(printTable(model), false);
      });
      cell.addEventListener("keydown", (event) => {
        if (composingKey(event)) return;
        const cols = model.headers.length;
        const totalRows = model.rows.length;
        if (event.key === "Tab") {
          event.preventDefault();
          const flat = (r + 1) * cols + c + (event.shiftKey ? -1 : 1);
          const maxFlat = (totalRows + 1) * cols;
          if (flat < 0) {
            hooks.onExit(-1);
          } else if (flat >= maxFlat) {
            appendRow(0);
          } else {
            const nextR = Math.floor(flat / cols) - 1;
            const nextC = flat % cols;
            focusCell(nextR, nextC);
          }
        } else if (event.key === "Enter" && !event.shiftKey) {
          event.preventDefault();
          if (r + 1 < totalRows) {
            focusCell(r + 1, c);
          } else {
            appendRow(c);
          }
        } else if (event.key === "ArrowUp" && r === -1) {
          event.preventDefault();
          hooks.onExit(-1);
        } else if (event.key === "ArrowDown" && r === totalRows - 1) {
          event.preventDefault();
          hooks.onExit(1);
        }
      });
    }
    return cell;
  };

  const rebuild = () => {
    const thead = document.createElement("thead");
    const headRow = document.createElement("tr");
    model.headers.forEach((h, c) => headRow.append(makeCell("th", -1, c, h)));
    thead.append(headRow);

    const tbody = document.createElement("tbody");
    model.rows.forEach((row, r) => {
      const tr = document.createElement("tr");
      row.forEach((val, c) => tr.append(makeCell("td", r, c, val)));
      tbody.append(tr);
    });
    table.replaceChildren(thead, tbody);
  };

  rebuild();
  scroll.append(table);
  wrap.append(scroll);

  if (editable) {
    const actions = make("div", "table-actions");
    const addRow = iconButton("table-btn", "plus", say("Add row"));
    addRow.append(say("Row"));
    addRow.addEventListener("click", () => appendRow(0));

    const addCol = iconButton("table-btn", "plus", say("Add column"));
    addCol.append(say("Column"));
    addCol.addEventListener("click", () => {
      model.headers.push("");
      for (const row of model.rows) row.push("");
      update();
      focusCell(-1, model.headers.length - 1);
    });

    const delRow = iconButton("table-btn subtle", "divider", say("Remove last row"));
    delRow.append(say("Row"));
    delRow.addEventListener("click", () => {
      if (model.rows.length > 1) {
        model.rows.pop();
        update();
      }
    });

    const delCol = iconButton("table-btn subtle", "divider", say("Remove last column"));
    delCol.append(say("Column"));
    delCol.addEventListener("click", () => {
      if (model.headers.length > 1) {
        model.headers.pop();
        for (const row of model.rows) row.pop();
        update();
      }
    });

    const removeBtn = iconButton("table-btn danger", "trash", say("Remove table"));
    removeBtn.addEventListener("click", () => hooks.onRemove());

    actions.append(addRow, addCol, delRow, delCol, removeBtn);
    wrap.append(actions);
  }

  return wrap;
}
