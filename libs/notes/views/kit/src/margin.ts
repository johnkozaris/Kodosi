import { say } from "@notes/words";
import { arrange, button, icon, label, make } from "./dom";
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
  readonly done: boolean;
  readonly text?: string;
}

export class Margin {
  readonly root = make("div", "gutter");
  private marks: readonly Mark[] = [];
  private keys: HTMLButtonElement[] = [];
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
    if (copies !== this.copies) this.keys = [];
    this.copies = copies;
    if (this.queued) return;
    this.queued = true;
    queueMicrotask(() => {
      this.queued = false;
      this.marks = this.wanted();
      this.put();
    });
  }

  private wanted(): Mark[] {
    const { lines } = this.editor;
    const prompts = this.copies ? blocks(lines) : [];
    const named = new Set(prompts.map(({ name }) => name));
    lines.forEach((_, at) => this.editor.lineAt(at)?.classList.toggle("named", named.has(at)));
    if (this.copies)
      return prompts.map(({ name, text }) => ({
        line: name,
        name: lines[name]?.text ?? "",
        done: false,
        text,
      }));
    return lines.flatMap(({ kind, text: name }, line) =>
      kind === "open" || kind === "done" ? { line, name, done: kind === "done" } : [],
    );
  }

  private put(): void {
    const { marks, editor } = this;
    const tops = marks.map(({ line }) => `${editor.lineAt(line)?.offsetTop ?? 0}px`);
    this.keys.length = Math.min(this.keys.length, marks.length);
    while (this.keys.length < marks.length) this.keys.push(this.key());
    marks.forEach(({ line, name, done }, at) => {
      const key = this.keys[at]!;
      key.style.top = tops[at]!;
      const { indent } = editor.lines[line]!;
      key.style.transform = indent ? `translateX(${indent * 1.25}rem)` : "";
      if (this.copies) label(key, name ? say("Copy {name}", { name }) : say("Copy"));
      else {
        key.setAttribute("aria-checked", String(done));
        key.setAttribute("aria-label", name || say("Checklist"));
      }
    });
    arrange(this.root, this.keys);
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
