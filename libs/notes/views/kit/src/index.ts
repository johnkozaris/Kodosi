import "./styles/index.css";
import type { ToView } from "@notes/contract";
import { language, useLanguage } from "@notes/words";
import { writeDates } from "./dates";
import { type Host, Sheet } from "./sheet";

type Theme = Readonly<Record<string, string>>;

export interface Options extends Omit<Host, "copy"> {
  theme?: Theme;
  language?: string;
  /** How the person writes dates, as a language tag with a region and a clock. */
  dates?: string;
  scale?: number;
  ready?(): void;
  copy?(text: string): void;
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
  pen: {
    down(x: number, y: number): void;
    up(
      points: readonly number[],
      straight: boolean,
      erasing: boolean,
    ): true | readonly number[] | undefined;
    cancel(): void;
  };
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

export function hosted(options: Options, post: (frame: string) => void): Hosted {
  for (const [index, face] of ["Regular", "Medium", "SemiBold", "Bold", "Heavy"].entries()) {
    document.fonts.add(
      new FontFace("App UI", `url(fonts/${face}.otf)`, {
        weight: String(400 + 100 * index),
        display: "swap",
      }),
    );
  }
  restyle(options.theme ?? {});
  rescale(options.scale ?? 1);
  useLanguage(options.language);
  writeDates(options.dates);
  document.documentElement.lang = language();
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
    restyle: (theme) => {
      restyle(theme);
      sheet.onResize();
    },
    rescale: (scale) => {
      rescale(scale);
      sheet.onResize();
    },
    pen: {
      down: (x, y) => sheet.pen?.down(x, y),
      up: (points, straight, erasing) => sheet.pen?.up(points, straight, erasing),
      cancel: () => sheet.cancelPen(),
    },
  };
}

declare global {
  interface Window {
    notesView: { hosted: typeof hosted };
  }
}

window.notesView = { hosted };
