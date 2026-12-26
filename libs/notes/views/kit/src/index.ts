import "./styles/index.css";
import type { FromSheet, ToView } from "@notes/contract";
import { language, useLanguage } from "@notes/words";
import { writeDates } from "./dates";
import type { Handover } from "./ink/handover";
import { Markup, type MarkupHost } from "./markup/markup";
import { type Host, Sheet } from "./sheet";

type Theme = Readonly<Record<string, string>>;

interface Look {
  theme?: Theme;
  language?: string;
  scale?: number;
}

export interface Options extends Look, Omit<Host, "copy"> {
  /** How the person writes dates, as a language tag with a region and a clock. */
  dates?: string;
  ready?(): void;
  copy?(text: string): void;
}

/** What an app calls while a pen of its own draws. */
interface Pen {
  down(x: number, y: number): void;
  up(
    points: readonly number[],
    straight: boolean,
    erasing: boolean,
  ): true | readonly number[] | undefined;
  cancel(): void;
}

export interface Hosted {
  deliver(frame: string): void;
  show(): void;
  hide(): void;
  dismiss(): void;
  /** Is over once the notebook has all that was written. */
  save(): Promise<void>;
  reopen(): void;
  restyle(theme: Theme): void;
  rescale(scale: number): void;
  pen: Pen;
}

export interface Marking {
  /** The line to the sheet is there, for the first time or again. */
  attach(): void;
  deliver(frame: string): void;
  /** Brings back what the person wrote before and did not send. */
  write(words: string): void;
  show(): void;
  hide(): void;
  dismiss(): void;
  restyle(theme: Theme): void;
  rescale(scale: number): void;
  pen: Pen;
}

// From iOS 27.3 on the page ends above the keyboard, but WebKit still counts that as an edge to keep free. A window of
// a Mac has no outer height.
visualViewport?.addEventListener("resize", () => {
  const keyboard = Math.max(0, outerHeight - innerHeight);
  document.documentElement.style.setProperty("--keyboard", `${keyboard}px`);
});

function restyle(theme: Theme): void {
  const root = document.documentElement;
  for (const [name, value] of Object.entries(theme)) {
    if (name === "scheme" || name === "motion" || name === "paper" || name === "typeface")
      root.dataset[name] = value;
    else root.style.setProperty(`--${name}`, value);
  }
}

function rescale(scale: number): void {
  document.documentElement.style.setProperty("--scale", String(scale));
}

function dress({ theme = {}, language: spoken, scale = 1 }: Look): void {
  for (const [index, face] of ["Regular", "Medium", "SemiBold", "Bold", "Heavy"].entries()) {
    document.fonts.add(
      new FontFace("App UI", `url(fonts/${face}.otf)`, {
        weight: String(400 + 100 * index),
        display: "swap",
      }),
    );
  }
  restyle(theme);
  rescale(scale);
  useLanguage(spoken);
  document.documentElement.lang = language();
}

/** Lets an app change how an open page looks. */
function looks(page: { onResize(): void }): Pick<Hosted, "restyle" | "rescale"> {
  return {
    restyle: (theme) => {
      restyle(theme);
      page.onResize();
    },
    rescale: (scale) => {
      rescale(scale);
      page.onResize();
    },
  };
}

function penOf(page: { readonly pen: Handover | undefined; cancelPen(): void }): Pen {
  return {
    down: (x, y) => page.pen?.down(x, y),
    up: (points, straight, erasing) => page.pen?.up(points, straight, erasing),
    cancel: () => page.cancelPen(),
  };
}

export function hosted(options: Options, post: (frame: string) => void): Hosted {
  dress(options);
  writeDates(options.dates);
  const { copy, ready, ...hooks } = options;
  const host: Host = {
    ...hooks,
    copy: async (text: string) => (copy ? copy(text) : navigator.clipboard.writeText(text)),
  };
  const sheet = new Sheet(host, (message) => post(JSON.stringify(message)));
  ready?.();
  return {
    deliver: (frame) => sheet.take(JSON.parse(frame) as ToView),
    show: () => sheet.show(),
    hide: () => sheet.hide(),
    dismiss: () => sheet.dismiss(),
    save: () => sheet.save(),
    reopen: () => sheet.reopen(),
    pen: penOf(sheet),
    ...looks(sheet),
  };
}

export function marking(options: Look & MarkupHost, post: (frame: string) => void): Marking {
  dress(options);
  const markup = new Markup(options, (message) => post(JSON.stringify(message)));
  return {
    attach: () => markup.attach(),
    deliver: (frame) => markup.take(JSON.parse(frame) as FromSheet),
    write: (words) => markup.write(words),
    show: () => markup.show(),
    hide: () => markup.hide(),
    dismiss: () => markup.dismiss(),
    pen: penOf(markup),
    ...looks(markup),
  };
}

declare global {
  interface Window {
    notesView: { hosted: typeof hosted };
    marksView: { hosted: typeof marking };
  }
}

window.notesView = { hosted };
window.marksView = { hosted: marking };
