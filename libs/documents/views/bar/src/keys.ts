import { button, element } from "@documents/client";
import { say } from "@documents/words";
import { Bold, ChevronDown, type IconNode, Italic, Underline } from "lucide";
import { keys } from "./keyboard";
import {
  attachMenu,
  closeFrom,
  focusFirst,
  giveTip,
  decorativeIcon as icon,
  type MenuEntry,
  openPopover,
} from "./popover";

/** How wide the bar has to be for a key. */
export type Fit = "wide" | "mid" | "narrow";

export function fit<E extends HTMLElement>(part: E, fits: Fit | undefined): E {
  if (fits) part.dataset.fits = fits;
  return part;
}

export function rule(fits?: Fit): HTMLElement {
  const line = element("span", "bar-rule");
  line.ariaHidden = "true";
  return fit(line, fits);
}

/** Parts that belong together and have one name. */
export function well(className: string, legend: string, role = "group"): HTMLElement {
  const made = element("div", className);
  made.role = role;
  made.ariaLabel = legend;
  return made;
}

export function toggle(node: IconNode, label: string, shortcut?: string): HTMLButtonElement {
  const made = button("bar-toggle", icon(node));
  giveTip(made, label, shortcut);
  return made;
}

export interface Key {
  element: HTMLButtonElement;
  show(look: { enabled: boolean }): void;
}

interface IconKey {
  label: string;
  icon: IconNode;
  shortcut?: string | undefined;
  fits?: Fit | undefined;
}

function iconKey(options: IconKey): Key {
  const key = fit(button("bar-key", icon(options.icon)), options.fits);
  giveTip(key, options.label, options.shortcut);
  return {
    element: key,
    show({ enabled }) {
      key.disabled = !enabled;
    },
  };
}

export function keyOf(options: IconKey & { press(): void }): Key {
  const key = iconKey(options);
  key.element.addEventListener("click", () => options.press());
  return key;
}

export function menuKey(
  options: IconKey & { align?: "start" | "end"; entries(): readonly MenuEntry[] },
): Key {
  const key = iconKey(options);
  attachMenu(key.element, options.entries, options.align);
  return key;
}

export function panelKey(options: IconKey & { build(): HTMLElement }): Key {
  const key = iconKey(options);
  key.element.addEventListener("click", ({ detail }) => {
    if (key.element.ariaExpanded === "true") return closeFrom(key.element);
    const content = options.build();
    openPopover(key.element, content, { kind: "panel" });
    // No finger or mouse made this click.
    if (detail === 0) focusFirst(content);
  });
  return key;
}

interface Toggle {
  label: string;
  icon: IconNode;
  shortcut?: string | undefined;
  press(): void;
}

export interface Toggles {
  element: HTMLElement;
  show(looks: readonly { active?: boolean; enabled?: boolean }[]): void;
}

export function wellOf(legend: string, toggles: readonly Toggle[], fits?: Fit): Toggles {
  const made = fit(well("bar-well", legend), fits);
  const keys = toggles.map(({ icon, label, shortcut, press }) => {
    const key = made.appendChild(toggle(icon, label, shortcut));
    key.addEventListener("click", () => press());
    return key;
  });
  return {
    element: made,
    show(looks) {
      for (const [index, key] of keys.entries()) {
        const { active = false, enabled = true } = looks[index] ?? {};
        key.ariaPressed = String(active);
        key.disabled = !enabled;
      }
    },
  };
}

export type MarkKeys<Name> = readonly {
  name: Name;
  label: string;
  icon: IconNode;
  shortcut?: string;
}[];

export const LETTER_MARKS: MarkKeys<"bold" | "italic" | "underline"> = [
  { name: "bold", label: say("Bold"), icon: Bold, shortcut: keys("B") },
  { name: "italic", label: say("Italic"), icon: Italic, shortcut: keys("I") },
  { name: "underline", label: say("Underline"), icon: Underline, shortcut: keys("U") },
];

export function marksOf<Name>(
  legend: string,
  marks: MarkKeys<Name>,
  isOn: (mark: Name) => boolean,
  change: (mark: Name) => void,
) {
  const press = (mark: Name) => () => {
    change(mark);
    refresh();
  };
  const toggles = wellOf(
    legend,
    marks.map((mark) => ({ ...mark, press: press(mark.name) })),
  );
  const refresh = () => toggles.show(marks.map(({ name }) => ({ active: isOn(name) })));
  refresh();
  return { element: toggles.element, refresh };
}

export interface Choice<V extends string> {
  value: V;
  label: string;
  icon?: IconNode;
  shortcut?: string;
}

/** One choice out of a few, with a thumb under the chosen one. */
export function segmentsOf<V extends string>(
  label: string,
  choices: readonly Choice<V>[],
  pick: (value: V) => void,
  fits?: Fit,
) {
  const track = fit(well("bar-segments", label, "radiogroup"), fits);
  const thumb = track.appendChild(element("span", "bar-thumb"));
  thumb.hidden = true;
  const buttons = choices.map((choice) => {
    const segment = track.appendChild(button("bar-segment"));
    segment.role = "radio";
    if (choice.icon) {
      segment.append(icon(choice.icon));
      giveTip(segment, choice.label, choice.shortcut);
    } else {
      segment.classList.add("bar-segment-words");
      segment.append(choice.label);
    }
    segment.addEventListener("click", () => pick(choice.value));
    return segment;
  });
  let chosen: HTMLButtonElement | undefined;
  const move = () => {
    thumb.hidden = !chosen || chosen.offsetWidth === 0;
    if (!chosen || thumb.hidden) return;
    thumb.style.width = `${chosen.offsetWidth}px`;
    thumb.style.transform = `translateX(${chosen.offsetLeft}px)`;
  };
  new ResizeObserver(move).observe(track);
  return {
    element: track,
    show(value: V | null) {
      chosen = buttons[choices.findIndex((choice) => choice.value === value)];
      for (const segment of buttons) segment.ariaChecked = String(segment === chosen);
      move();
    },
  };
}

/** A key that says what is chosen, and opens a menu of the others. */
export function pickerOf(options: {
  label: string;
  width: number;
  fits?: Fit | undefined;
  entries(): readonly MenuEntry[];
}) {
  const text = element("span", "bar-picker-text");
  const picker = fit(button("bar-picker", text, icon(ChevronDown)), options.fits);
  picker.style.maxWidth = `${options.width}px`;
  giveTip(picker, options.label);
  attachMenu(picker, options.entries);
  return {
    element: picker,
    show(value: string, enabled = true) {
      text.textContent = value;
      picker.ariaDescription = value;
      picker.disabled = !enabled;
    },
  };
}
