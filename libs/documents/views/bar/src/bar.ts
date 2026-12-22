import { say } from "@documents/words";
import { Eye, Redo2, Undo2 } from "lucide";
import { keys } from "./keyboard";
import { type Fit, type Key, keyOf } from "./parts";
import { closePopover, decorativeIcon } from "./popover";

type Part = HTMLElement | { readonly element: HTMLElement };

function elementOf(part: Part): HTMLElement {
  return part instanceof HTMLElement ? part : part.element;
}

/** The bar above a file: its keys, and at the end what is there for readers too. */
export class Bar {
  readonly element = document.createElement("div");
  private readonly end: readonly Part[];
  private refresh = () => {};
  private waiting = 0;

  constructor(label: string, ...end: Part[]) {
    this.end = end;
    this.element.className = "document-bar";
    this.element.role = "toolbar";
    this.element.ariaLabel = label;
    this.element.addEventListener("mousedown", (event) => {
      if (!(event.target as HTMLElement).closest("input")) event.preventDefault();
    });
  }

  shows(part: Fit): boolean {
    return this.element.querySelector(`[data-fits="${part}"]`)?.checkVisibility() ?? false;
  }

  /** Shows these keys, or that the file can only be read. */
  show(keys: readonly Part[] | null, refresh = () => {}): void {
    closePopover();
    const gap = document.createElement("span");
    gap.className = "bar-gap";
    const parts = [...(keys ?? [readOnly()]), gap, ...this.end];
    this.element.replaceChildren(...parts.map(elementOf));
    this.refresh = refresh;
    refresh();
  }

  /** Brings the keys up to date before the next picture. */
  update(): void {
    this.waiting ||= requestAnimationFrame(() => {
      this.waiting = 0;
      this.refresh();
    });
  }
}

function readOnly(): HTMLElement {
  const label = document.createElement("span");
  label.className = "bar-read-only";
  label.append(decorativeIcon(Eye), say("Read only"));
  return label;
}

export function undoKey(press: () => void): Key {
  return keyOf({ label: say("Undo"), icon: Undo2, shortcut: keys("Z"), press });
}

export function redoKey(press: () => void, fits?: Fit): Key {
  const shortcut = keys("Z", { shift: true });
  return keyOf({ label: say("Redo"), icon: Redo2, shortcut, fits, press });
}
