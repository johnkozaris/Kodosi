import { say } from "@notes/words";
import { arrange, button, label, make } from "../dom";
import { icon } from "../signs";
import type { Editor } from "./editor";
import { blocks } from "./lines";

interface Hooks {
  toggled(line: number): void;
  copied(text: string, key: HTMLButtonElement): void;
}

/** What stands beside a line: the box of a task, or on a page of prompts a key that copies one. */
interface Mark {
  readonly line: number;
  readonly name: string;
  readonly top: number;
  readonly indent: number;
  readonly done: boolean;
  readonly text?: string;
}

function alike(one: Mark, other: Mark | undefined): boolean {
  return (
    one.name === other?.name &&
    one.top === other.top &&
    one.indent === other.indent &&
    one.done === other.done
  );
}

export class Margin {
  readonly root = make("div", "gutter");
  /** The marks that show, and the key of each. */
  private marks: readonly Mark[] = [];
  private keys: HTMLButtonElement[] = [];
  /** The lines that name a prompt. */
  private named: ReadonlySet<HTMLElement> = new Set();
  private copies = false;
  private queued = false;
  private readonly editor: Editor;

  constructor(editor: Editor, hooks: Hooks) {
    this.editor = editor;
    const under = ({ target }: Event) => {
      const key = target instanceof Element ? target.closest("button") : null;
      const mark = key ? this.marks[this.keys.indexOf(key)] : undefined;
      return key && mark ? { key, ...mark } : undefined;
    };
    this.root.addEventListener("click", (event) => {
      const mark = under(event);
      if (!mark) return;
      if (mark.text === undefined) hooks.toggled(mark.line);
      else hooks.copied(mark.text, mark.key);
    });
    // The caret stays where it is.
    this.root.addEventListener("pointerdown", (event) => {
      if (event.pointerType !== "touch" && !this.copies && under(event)) event.preventDefault();
    });
    this.root.addEventListener("dragstart", (event) => {
      const { text, line } = under(event) ?? {};
      if (!text?.trim() || line === undefined || !event.dataTransfer) {
        event.preventDefault();
        return;
      }
      event.dataTransfer.setData("text/plain", text);
      event.dataTransfer.effectAllowed = "copy";
      const name = editor.lineAt(line);
      if (name) event.dataTransfer.setDragImage(name, 0, name.offsetHeight / 2);
    });
  }

  draw(copies: boolean): void {
    if (copies !== this.copies) [this.keys, this.marks] = [[], []];
    this.copies = copies;
    if (this.queued) return;
    this.queued = true;
    queueMicrotask(() => {
      this.queued = false;
      this.put(this.wanted());
    });
  }

  private wanted(): Mark[] {
    const { lines } = this.editor;
    const prompts = this.copies ? blocks(lines) : [];
    this.nameLines(prompts.map(({ name }) => name));
    const beside = (line: number) => ({
      line,
      name: lines[line]?.text ?? "",
      top: this.editor.lineAt(line)?.offsetTop ?? 0,
      indent: lines[line]?.indent ?? 0,
    });
    if (this.copies)
      return prompts.map(({ name, text }) => ({ ...beside(name), done: false, text }));
    return lines.flatMap(({ kind }, line) =>
      kind === "open" || kind === "done" ? { ...beside(line), done: kind === "done" } : [],
    );
  }

  private nameLines(lines: readonly number[]): void {
    const named = new Set(lines.flatMap((line) => this.editor.lineAt(line) ?? []));
    for (const line of this.named) if (!named.has(line)) line.classList.remove("named");
    for (const line of named) if (!this.named.has(line)) line.classList.add("named");
    this.named = named;
  }

  /** Changes only the keys that say something else now, because this happens for each letter that somebody types. */
  private put(marks: readonly Mark[]): void {
    this.keys = marks.map((mark, at) => {
      const key = this.keys[at] ?? this.key();
      if (!alike(mark, this.marks[at])) this.dress(key, mark);
      return key;
    });
    this.marks = marks;
    arrange(this.root, this.keys);
  }

  private dress(key: HTMLButtonElement, { name, top, indent, done }: Mark): void {
    key.style.top = `${top}px`;
    key.style.transform = indent ? `translateX(${indent * 1.25}rem)` : "";
    if (this.copies) label(key, name ? say("Copy {name}", { name }) : say("Copy"));
    else {
      key.setAttribute("aria-checked", String(done));
      key.setAttribute("aria-label", name || say("Checklist"));
    }
  }

  private key(): HTMLButtonElement {
    const key = button(this.copies ? "copy" : "box");
    if (this.copies) {
      key.draggable = true;
      key.append(icon("copy"), icon("check"));
    } else {
      key.setAttribute("role", "checkbox");
      key.tabIndex = -1;
      key.append(icon("checkbox"), icon("checked"));
    }
    return key;
  }
}
