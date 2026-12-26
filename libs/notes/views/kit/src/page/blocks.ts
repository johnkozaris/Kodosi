import type { FileMeta, Ink } from "@notes/contract";
import { say } from "@notes/words";
import { fileBadge, formatBytes, isImageMime, showLightbox } from "../book/attachments";
import type { LoadedFile } from "../book/files";
import { composingKey, iconButton, make } from "../dom";
import { inkSheet, redraw, resize, sheet, WIDE } from "../ink/ink";
import type { Editor } from "./editor";
import { BLANK, type Line } from "./lines";
import { renderTableBlock } from "./table";

export interface BlockHooks {
  copied(line: number): void;
  getFile(id: string): LoadedFile | undefined;
  saveFile(id: string, meta: FileMeta): void;
  showFile?: ((path: string) => void) | undefined;
  surfacesChanged(): void;
}

const MOST_IMAGE_HEIGHT = WIDE * 4;

/** Whether the caret stands in the first line of some code, or in its last one. */
function atEdge(code: HTMLElement, by: -1 | 1): boolean {
  const selection = getSelection();
  if (!selection?.isCollapsed || !code.contains(selection.focusNode)) return false;
  const beyond = document.createRange();
  beyond.selectNodeContents(code);
  if (by < 0) beyond.setEnd(selection.focusNode!, selection.focusOffset);
  else beyond.setStart(selection.focusNode!, selection.focusOffset);
  // A break at the very end begins no line that shows.
  return (by < 0 ? /^.*$/ : /^.*\n?$/).test(beyond.toString());
}

/** What stands between the runs of text: drawings, attachments, tables, code and dividers. */
export class Blocks {
  private drawings = new Map<string, HTMLElement>();
  /** Drawings whose strokes wait until they come near to what shows. */
  private readonly unfilled = new Set<HTMLElement>();
  private filler: IntersectionObserver | undefined;
  private filling = 0;
  private readonly editor: Editor;
  private readonly hooks: BlockHooks;

  constructor(editor: Editor, hooks: BlockHooks) {
    this.editor = editor;
    this.hooks = hooks;
  }

  /** Hands out the drawings that show now, so that a page that shows them again can keep them. */
  start(): Map<string, HTMLElement> {
    const { drawings } = this;
    this.drawings = new Map();
    return drawings;
  }

  end(): void {
    for (const element of this.unfilled) if (!element.isConnected) this.forget(element);
  }

  forget(element: HTMLElement): void {
    if (this.unfilled.delete(element)) this.filler?.unobserve(element);
  }

  /** What a pen does not write on. */
  get apart(): Iterable<Element> {
    return this.editor.root.querySelectorAll(
      ".file-card, .file-img-bar, .code-block, .table-wrap, .hr-block",
    );
  }

  /** The drawing that shows most of itself. */
  drawingIn(view: DOMRect): string | undefined {
    let best: string | undefined;
    let most = 0;
    for (const [id, element] of this.drawings) {
      const box = element.getBoundingClientRect();
      const seen = Math.min(view.bottom, box.bottom) - Math.max(view.top, box.top);
      if (seen > most) [best, most] = [id, seen];
    }
    return best;
  }

  /** `shown` is what showed the line until now. */
  block(
    line: Line,
    rows: string[],
    drawings: Map<string, HTMLElement>,
    shown: HTMLElement | undefined,
  ): HTMLElement {
    switch (line.kind) {
      case "ink":
        return this.drawing(line.text, drawings);
      case "file":
        return shown ? this.fileAgain(shown) : this.fileBlock(line.text);
      case "code":
        return this.codeBlock(line);
      case "table":
        return this.tableBlock(rows);
      case "space":
        return this.space();
      default:
        return this.divider();
    }
  }

  fileBlock(id: string): HTMLElement {
    const meta = this.editor.files[id] ?? {
      name: say("Attachment"),
      mime: "application/octet-stream",
      size: 0,
    };
    const loaded = this.hooks.getFile(id);
    const wrap = make("div", "ln file-block");
    wrap.dataset.kind = "file";
    wrap.dataset.file = id;
    wrap.tabIndex = 0;

    const image = isImageMime(meta.mime, meta.name) && !!loaded?.data;
    const actions = make("div", "file-actions");
    if (image) actions.addEventListener("click", (event) => event.stopPropagation());
    const path = meta.localPath;
    const showFile = this.hooks.showFile;
    if (!image && path && showFile) {
      const show = iconButton("sign file-btn", "folder", say("Show in folder"));
      show.addEventListener("click", () => showFile(path));
      actions.append(show);
    }
    if (loaded?.data) {
      const save = iconButton("sign file-btn", "save", say("Save file"));
      save.addEventListener("click", () => this.hooks.saveFile(id, meta));
      actions.append(save);
    }
    if (this.editor.writable) {
      const remove = iconButton("sign file-btn danger", "trash", say("Remove"));
      remove.addEventListener("click", () => this.editor.remove(wrap));
      actions.append(remove);
    }

    if (image) {
      const src = `data:${loaded.mime || meta.mime};base64,${loaded.data}`;
      const key = `file:${id}`;
      wrap.classList.add("is-image");
      const img = document.createElement("img");
      img.className = "file-img";
      img.alt = meta.name;
      img.draggable = false;
      const display = (ink: Ink) => {
        wrap.dataset.ink = key;
        img.style.aspectRatio = `${WIDE} / ${ink.height}`;
        wrap.prepend(sheet(ink));
        if (ink.strokes.length) this.later(wrap);
      };
      const ink = this.editor.inks[key];
      if (ink) display(ink);
      else {
        img.addEventListener("load", () => {
          if (!wrap.isConnected || !img.naturalWidth || !img.naturalHeight) return;
          const height = Math.round((WIDE * img.naturalHeight) / img.naturalWidth);
          display({ height: Math.max(1, Math.min(MOST_IMAGE_HEIGHT, height)), strokes: [] });
          this.hooks.surfacesChanged();
        });
      }
      img.src = src;
      img.addEventListener("click", (event) => {
        if (
          this.editor.writable &&
          (this.editor.hand.drawWithPointer || event.pointerType === "pen")
        )
          return;
        showLightbox(
          meta.name,
          src,
          this.editor.inks[key],
          () => this.hooks.saveFile(id, meta),
          this.hooks.surfacesChanged,
        );
      });
      const overlay = make("div", "file-img-bar");
      overlay.append(
        make("span", "file-img-name clip", `${meta.name} · ${formatBytes(meta.size)}`),
        actions,
      );
      wrap.append(img, overlay);
      return wrap;
    }

    const card = make("div", "file-card");
    const badge = make("span", "file-badge", fileBadge(meta.mime, meta.name));
    const info = make("div", "file-info");
    info.append(make("span", "file-name clip", meta.name));
    const details = path ? `${formatBytes(meta.size)} · ${path}` : formatBytes(meta.size);
    info.append(make("span", "file-meta clip", details));
    card.append(badge, info, actions);
    wrap.append(card);
    return wrap;
  }

  /** A file that shows already stays, or its picture would come once more with each new line. */
  private fileAgain(element: HTMLElement): HTMLElement {
    const svg = inkSheet(element);
    if (svg && !this.unfilled.has(element)) {
      const { height } = svg.viewBox.baseVal;
      redraw(svg, this.editor.inks[element.dataset.ink ?? ""] ?? { height, strokes: [] });
    }
    return element;
  }

  later(element: HTMLElement): void {
    this.unfilled.add(element);
    this.filler ??= new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting && entry.target instanceof HTMLElement) this.fill(entry.target);
        }
      },
      { root: this.editor.scroller ?? null, rootMargin: "50% 0px" },
    );
    this.filler.observe(element);
    this.filling ||= requestAnimationFrame(() => {
      this.filling = 0;
      const view = (this.editor.scroller ?? document.documentElement).getBoundingClientRect();
      const seen = [...this.unfilled].filter((element) => {
        const box = element.getBoundingClientRect();
        return box.bottom >= view.top && box.top <= view.bottom;
      });
      for (const element of seen) this.fill(element);
    });
  }

  fill(element: HTMLElement): void {
    if (!this.unfilled.delete(element)) return;
    this.filler?.unobserve(element);
    const ink = this.editor.inks[element.dataset.ink ?? ""];
    const svg = inkSheet(element);
    if (ink && svg) redraw(svg, ink);
  }

  private tableBlock(rows: readonly string[]): HTMLElement {
    const block = renderTableBlock(rows, this.editor.canType, {
      onChange: (rows, structure) => {
        const lines = rows.map((text): Line => ({ kind: "table", text }));
        this.editor.rewrite(block, lines, structure);
      },
      onRemove: () => this.editor.remove(block),
      onExit: (by) => this.editor.leaveBlock(block, by),
    });
    return block;
  }

  /** The room for ink above an answer. Who clicks there goes on with the words above it. */
  private space(): HTMLElement {
    const space = make("div", "space");
    space.dataset.kind = "space";
    space.addEventListener("click", ({ pointerType }) => {
      if (pointerType !== "pen" && !this.editor.hand.drawWithPointer)
        this.editor.leaveBlock(space, -1);
    });
    return space;
  }

  private divider(): HTMLElement {
    const block = make("div", "ln hr-block");
    block.dataset.kind = "hr";
    block.tabIndex = 0;
    block.setAttribute("role", "separator");
    block.append(document.createElement("hr"));
    if (this.editor.writable) {
      const remove = iconButton("sign hr-del", "close", say("Remove"));
      remove.addEventListener("pointerdown", (event) => event.preventDefault());
      remove.addEventListener("click", (event) => {
        event.stopPropagation();
        this.editor.remove(block);
      });
      block.append(remove);
    }
    return block;
  }

  private codeBlock({ text, lang = "" }: Line): HTMLElement {
    const wrap = make("div", "ln code-block");
    wrap.dataset.kind = "code";
    wrap.tabIndex = 0;
    const name = document.createElement("input");
    const body = document.createElement("pre");
    const write = () => {
      const lang = name.value.trim();
      const text = body.textContent ?? "";
      this.editor.rewrite(wrap, [{ kind: "code", text, ...(lang && { lang }) }]);
    };
    name.className = "code-lang";
    name.type = "text";
    name.value = lang;
    name.placeholder = say("Code");
    name.disabled = !this.editor.canType;
    name.addEventListener("input", write);

    const actions = make("div", "code-actions");
    const copy = iconButton("sign code-btn", "copy", say("Copy code"));
    copy.addEventListener("click", () => this.hooks.copied(this.editor.lineOf(wrap)));
    actions.append(copy);
    if (this.editor.writable) {
      const remove = iconButton("sign code-btn danger", "trash", say("Remove"));
      remove.addEventListener("click", () => this.editor.remove(wrap));
      actions.append(remove);
    }
    const head = make("div", "code-head");
    head.append(name, actions);

    body.className = "code-body";
    body.textContent = text;
    if (this.editor.canType) {
      body.contentEditable = "plaintext-only";
      body.addEventListener("input", write);
      body.addEventListener("keydown", (event) => {
        if (composingKey(event)) return;
        if (event.key === "Tab") {
          event.preventDefault();
          document.execCommand("insertText", false, "  ");
        } else if (event.key === "Backspace" && !body.textContent) {
          event.preventDefault();
          const line = this.editor.lineOf(wrap);
          this.editor.apply({ lines: this.editor.lines.with(line, BLANK), caret: { line, at: 0 } });
        } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
          const by = event.key === "ArrowUp" ? -1 : 1;
          if (event.shiftKey || !atEdge(body, by)) return;
          event.preventDefault();
          this.editor.leaveBlock(wrap, by);
        }
      });
    }
    wrap.append(head, body);
    return wrap;
  }

  private drawing(id: string, before: Map<string, HTMLElement>): HTMLElement {
    let element = before.get(id);
    before.delete(id);
    if (element) {
      element.classList.remove("armed");
    } else {
      element = document.createElement("div");
      element.className = "ln";
      element.dataset.kind = "ink";
      element.dataset.ink = id;
      element.tabIndex = 0;
      element.setAttribute("role", "group");
      element.setAttribute("aria-label", say("Drawing"));
    }
    const ink = this.editor.inks[id];
    const svg = inkSheet(element);
    if (!ink) {
      element.querySelector(":scope > .sketch")?.remove();
      svg?.remove();
    } else if (!svg) {
      element.prepend(sheet(ink));
      this.later(element);
    } else if (this.unfilled.has(element)) {
      resize(svg, ink);
    } else {
      redraw(svg, ink);
    }
    this.drawings.set(id, element);
    return element;
  }
}
