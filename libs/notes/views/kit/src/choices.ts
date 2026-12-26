import type { Color, Tip } from "@notes/contract";
import { say } from "@notes/words";
import { button, label, make } from "./dom";
import { colorsOf } from "./ink/pens";

/** One of several keys of which one is on. */
export function choice(
  className: string,
  words: string,
  chosen: boolean,
  run: () => void,
): HTMLButtonElement {
  const key = button(className);
  key.setAttribute("role", "radio");
  key.setAttribute("aria-checked", String(chosen));
  label(key, words);
  key.addEventListener("click", run);
  return key;
}

export function choices(
  className: string,
  words: string,
  keys: readonly HTMLElement[],
): HTMLElement {
  const group = make("div", className);
  group.setAttribute("role", "radiogroup");
  group.setAttribute("aria-label", words);
  group.append(...keys);
  return group;
}

/** A row that is on or off. */
export function onOff(words: string, on: boolean, run: (on: boolean) => void): HTMLButtonElement {
  const key = button("switch", words);
  key.setAttribute("role", "switch");
  key.setAttribute("aria-checked", String(on));
  key.addEventListener("click", () => {
    const now = key.getAttribute("aria-checked") !== "true";
    key.setAttribute("aria-checked", String(now));
    run(now);
  });
  return key;
}

export function colorName(color: Color | undefined): string {
  switch (color) {
    case undefined:
      return say("Ink");
    case "blue":
      return say("Blue");
    case "red":
      return say("Red");
    case "green":
      return say("Green");
    case "orange":
      return say("Orange");
    case "purple":
      return say("Purple");
    case "yellow":
      return say("Yellow");
  }
}

/** Gives an element the ink of a pen. */
export function paint({ dataset }: HTMLElement, tip: Tip, color: Color | undefined): void {
  dataset.tool = tip === "marker" ? "marker" : "pen";
  if (color) dataset.color = color;
  else delete dataset.color;
}

/** The colors that a pen with this tip can have. */
export function swatches(
  tip: Tip,
  chosen: (color: Color | undefined) => boolean,
  pick: (color: Color | undefined) => void,
): HTMLElement {
  const keys = colorsOf(tip).map((color) => {
    const key = choice("swatch", colorName(color), chosen(color), () => pick(color));
    paint(key, tip, color);
    return key;
  });
  return choices("swatches", say("Color"), keys);
}
