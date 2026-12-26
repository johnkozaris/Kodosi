import { say } from "@notes/words";
import { button, make, menuKey, popover } from "./dom";

export interface SharePayload {
  readonly title: string;
  readonly text: string;
  readonly plainText: string;
}

interface Hooks {
  getPayload(scope: "note" | "selection"): SharePayload;
  hasSelection(): boolean;
  hasInk(): boolean;
  inkOnly(): boolean;
  saveInk(): void;
  copyMarkdown(payload: SharePayload): void;
  copyPlain(payload: SharePayload): void;
  exportMarkdown(payload: SharePayload): void;
  systemShare?(payload: SharePayload): void;
}

export class SharePopover {
  readonly root = popover("notes-share", say("Share"), () => this.open(), "share-popover");
  private scope: "note" | "selection" = "note";
  private readonly hooks: Hooks;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
  }

  private open(): void {
    this.scope = this.hooks.hasSelection() ? "selection" : "note";
    this.render();
  }

  private render(): void {
    const parts: HTMLElement[] = [];

    if (this.hooks.hasSelection()) {
      const seg = make("div", "scope-seg");
      for (const [scope, name] of [
        ["selection", say("Selection")],
        ["note", say("Whole note")],
      ] as const) {
        const key = button("scope-btn", name);
        key.setAttribute("aria-pressed", String(this.scope === scope));
        key.addEventListener("click", () => {
          this.scope = scope;
          this.render();
        });
        seg.append(key);
      }
      parts.push(seg);
    }

    const inkOnly = this.scope === "note" && this.hooks.inkOnly();
    const actions = make("div", "pop-section");
    const { hasInk, saveInk, copyMarkdown, copyPlain, exportMarkdown, systemShare } = this.hooks;
    if (this.scope === "note" && hasInk())
      actions.append(menuKey("save", say("Save ink as PNG"), saveInk));
    if (!inkOnly) {
      const give = (take: (payload: SharePayload) => void) => () =>
        take(this.hooks.getPayload(this.scope));
      actions.append(
        menuKey("copy", say("Copy as Markdown"), give(copyMarkdown)),
        menuKey("file", say("Copy plain text"), give(copyPlain)),
        menuKey("save", say("Export Markdown (.md)"), give(exportMarkdown)),
      );
      if (systemShare) actions.append(menuKey("share", say("Share…"), give(systemShare)));
    }
    this.root.replaceChildren(...parts, actions);
  }
}
