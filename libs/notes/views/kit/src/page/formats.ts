import { say } from "@notes/words";
import { button, iconButton, label } from "../dom";
import type { IconName } from "../signs";

export type InlineFormat = "bold" | "italic" | "strike" | "code";
export type InsertAction =
  | "h1"
  | "h2"
  | "h3"
  | "ul"
  | "ol"
  | "open"
  | "quote"
  | "code"
  | "table"
  | "hr"
  | "ink"
  | "file"
  | "timestamp";

/** What can come to the lines at the caret, in the order of the menu that a slash opens. */
export const BLOCKS: Readonly<
  Record<InsertAction, { icon: IconName; title(): string; words: string }>
> = {
  h1: { icon: "format", title: () => say("Heading 1"), words: "h1 heading title" },
  h2: { icon: "format", title: () => say("Heading 2"), words: "h2 heading subtitle" },
  h3: { icon: "format", title: () => say("Heading 3"), words: "h3 heading section" },
  ul: { icon: "bullet", title: () => say("Bullet list"), words: "bullet list ul" },
  ol: { icon: "numbered", title: () => say("Numbered list"), words: "numbered list ol" },
  open: { icon: "checklist", title: () => say("Checklist"), words: "todo task check" },
  table: { icon: "table", title: () => say("Table"), words: "table grid columns" },
  quote: { icon: "quote", title: () => say("Quote"), words: "quote callout" },
  code: { icon: "codeBlock", title: () => say("Code block"), words: "code snippet block" },
  hr: { icon: "divider", title: () => say("Divider"), words: "divider rule line hr" },
  ink: { icon: "pen", title: () => say("Sketch"), words: "draw sketch pen ink" },
  file: { icon: "attach", title: () => say("Attach file"), words: "file image attach" },
  timestamp: { icon: "clock", title: () => say("Date & time"), words: "date time now stamp" },
};

const FORMATS: readonly [InlineFormat, string, () => string][] = [
  ["bold", "B", () => say("Bold")],
  ["italic", "I", () => say("Italic")],
  ["strike", "S", () => say("Strikethrough")],
  ["code", "", () => say("Inline code")],
];

function letterKey(className: string, letters: string, title: string): HTMLButtonElement {
  const key = button(className, letters);
  label(key, title);
  return key;
}

export function blockKey(
  className: string,
  action: InsertAction,
  run: (action: InsertAction) => void,
): HTMLButtonElement {
  const { icon, title } = BLOCKS[action];
  const key = /^h\d$/.test(action)
    ? letterKey(className, action.toUpperCase(), title())
    : iconButton(className, icon, title());
  key.addEventListener("click", () => run(action));
  return key;
}

export function inlineKeys(
  className: string,
  run: (format: InlineFormat) => void,
): HTMLButtonElement[] {
  return FORMATS.map(([format, letter, title]) => {
    const key = letter
      ? letterKey(`${className} fmt-${format}`, letter, title())
      : iconButton(className, "code", title());
    key.addEventListener("click", () => run(format));
    return key;
  });
}
