import { button, cssString, element } from "@documents/client";
import { say } from "@documents/words";
import { Baseline, type IconNode, Minus, Plus } from "lucide";
import { composingKey } from "./keyboard";
import { type Choice, type Fit, fit, pickerOf, segmentsOf, toggle, well } from "./keys";
import { closePopover, giveTip, decorativeIcon as icon, openPopover, reposition } from "./popover";

export function openPanel(anchor: HTMLElement, content: HTMLElement): void {
  openPopover(anchor, content, { kind: "panel" });
  const field = content.querySelector<HTMLInputElement>("input:enabled");
  if (field) {
    field.focus();
    field.select();
  } else if (document.activeElement === anchor) {
    content.tabIndex = -1;
    content.focus({ preventScroll: true });
  }
}

export type PanelRow = readonly [name: string, control: HTMLElement];

export function panelOf(rows: readonly PanelRow[], ...foot: HTMLElement[]): HTMLElement {
  const cells = rows.flatMap(([name, control]) => [
    element("span", "bar-panel-name", name),
    control,
  ]);
  return element("div", "", element("div", "bar-panel-rows", ...cells), ...foot);
}

export function footOf(
  keys: readonly { label: string; icon: IconNode; press(): void }[],
): HTMLElement {
  const buttons = keys.map((key) => {
    const made = button("bar-panel-key", icon(key.icon), key.label);
    made.addEventListener("click", () => {
      closePopover();
      key.press();
    });
    return made;
  });
  return element("div", "bar-panel-foot", ...buttons);
}

export function choiceRow<V extends string>(
  name: string,
  label: string,
  choices: readonly Choice<V>[],
  chosen: V | null,
  pick: (value: V) => void,
): PanelRow {
  const segments = segmentsOf(label, choices, (value) => {
    pick(value);
    segments.show(value);
  });
  segments.show(chosen);
  return [name, segments.element];
}

const FONTS = [
  "Aptos",
  "Arial",
  "Calibri",
  "Cambria",
  "Courier New",
  "Georgia",
  "Helvetica",
  "Times New Roman",
  "Verdana",
];

export function fontRow(read: () => string, choose: (name: string) => void): PanelRow {
  const label = say("Font");
  const font = pickerOf({
    label,
    width: 200,
    entries: () => {
      const current = read();
      const names = FONTS.includes(current) ? FONTS : [current, ...FONTS];
      return names.map((name) => ({
        label: name,
        checked: name === current,
        look: { fontFamily: `${cssString(name)}, sans-serif` },
        run: () => {
          choose(name);
          font.show(name);
        },
      }));
    },
  });
  font.show(read());
  return [label, font.element];
}

export interface Swatch {
  value: string | null;
  label: string;
  fill?: string;
  icon?: IconNode;
}

export function colourRow(
  current: string | null,
  choose: (value: string | null) => void,
): PanelRow {
  const colors: readonly Swatch[] = [
    { value: null, label: say("Automatic"), icon: Baseline },
    { value: "#7F7F7F", label: say("Gray") },
    { value: "#C00000", label: say("Dark red") },
    { value: "#E97132", label: say("Orange") },
    { value: "#00B050", label: say("Green") },
    { value: "#0070C0", label: say("Blue") },
    { value: "#002060", label: say("Dark blue") },
    { value: "#7030A0", label: say("Purple") },
  ];
  const label = say("Colour");
  return [label, swatchesOf(label, colors, current, choose)];
}

export function swatchesOf(
  legend: string,
  swatches: readonly Swatch[],
  chosen: string | null,
  pick: (value: string | null) => void,
): HTMLElement {
  const row = well("bar-swatches", legend, "radiogroup");
  for (const { value, label, fill, icon: node } of swatches) {
    const swatch = row.appendChild(button("bar-swatch", ...(node ? [icon(node)] : [])));
    swatch.role = "radio";
    swatch.style.backgroundColor = fill ?? value ?? "var(--well)";
    swatch.ariaChecked = String(value?.toLowerCase() === chosen?.toLowerCase());
    giveTip(swatch, label);
    swatch.addEventListener("click", () => {
      for (const other of row.children) other.ariaChecked = String(other === swatch);
      pick(value);
    });
  }
  return row;
}

export function sizeStepper(
  sizes: readonly number[],
  read: () => number,
  choose: (points: number) => void,
  fits?: Fit,
) {
  const step = (find: () => number | undefined) => () => {
    const next = find();
    if (next === undefined) return;
    choose(next);
    show(read());
  };
  const smaller = toggle(Minus, say("Smaller"));
  const larger = toggle(Plus, say("Larger"));
  smaller.addEventListener(
    "click",
    step(() => sizes.findLast((point) => point < read())),
  );
  larger.addEventListener(
    "click",
    step(() => sizes.find((point) => point > read())),
  );
  const value = element("span", "bar-stepper-value");
  const made = fit(well("bar-well bar-stepper", say("Size")), fits);
  made.append(smaller, value, larger);
  const show = (points: number) => {
    value.textContent = String(Math.round(points * 2) / 2);
    smaller.disabled = points <= (sizes[0] ?? 0);
    larger.disabled = points >= (sizes.at(-1) ?? 0);
  };
  show(read());
  return { element: made, show };
}

/** A grid of squares to choose how large a table is. */
export function sizeGridOf(options: {
  label: string;
  columns: number;
  rows: number;
  pick(columns: number, rows: number): void;
}): HTMLElement {
  const grid = well("bar-size-grid", options.label);
  grid.style.gridTemplateColumns = `repeat(${options.columns}, auto)`;
  const size = element("div", "bar-size-text");
  const cells: HTMLButtonElement[] = [];
  const light = (columns: number, rows: number) => {
    for (const [index, cell] of cells.entries()) {
      const lit = index % options.columns < columns && Math.floor(index / options.columns) < rows;
      cell.toggleAttribute("data-lit", lit);
    }
    size.textContent = columns > 0 ? `${columns} × ${rows}` : options.label;
  };
  for (let row = 1; row <= options.rows; row++) {
    for (let column = 1; column <= options.columns; column++) {
      const cell = grid.appendChild(button("bar-size-cell"));
      cell.ariaLabel = `${column} × ${row}`;
      cell.addEventListener("pointerenter", () => light(column, row));
      cell.addEventListener("focus", () => light(column, row));
      cell.addEventListener("click", () => {
        closePopover();
        options.pick(column, row);
      });
      cells.push(cell);
    }
  }
  grid.addEventListener("pointerleave", () => light(0, 0));
  grid.addEventListener("keydown", (event) => {
    if (composingKey(event)) return;
    const at = cells.indexOf(document.activeElement as HTMLButtonElement);
    const column = at % options.columns;
    const steps: Record<string, number> = {
      ArrowRight: column < options.columns - 1 ? 1 : 0,
      ArrowLeft: column > 0 ? -1 : 0,
      ArrowDown: options.columns,
      ArrowUp: -options.columns,
    };
    const step = steps[event.key];
    if (at < 0 || step === undefined) return;
    event.preventDefault();
    cells[at + step]?.focus();
  });
  light(0, 0);
  return element("div", "bar-size", grid, size);
}

/** A panel with one field. Enter hands over the text, or shows why it cannot be taken. */
export function fieldPanel(
  label: string,
  value: string,
  take: (text: string) => string | undefined,
): HTMLElement {
  const field = element("input", "bar-field");
  field.ariaLabel = label;
  field.value = value;
  field.enterKeyHint = "done";
  field.spellcheck = false;
  const note = element("div", "bar-panel-note");
  note.role = "alert";
  field.addEventListener("input", () => {
    if (!note.textContent) return;
    field.ariaInvalid = null;
    note.textContent = "";
    reposition();
  });
  field.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" || composingKey(event)) return;
    event.preventDefault();
    const error = take(field.value.trim());
    if (!error) return;
    field.ariaInvalid = "true";
    note.textContent = error;
    reposition();
  });
  return panelOf([[label, field]], note);
}
