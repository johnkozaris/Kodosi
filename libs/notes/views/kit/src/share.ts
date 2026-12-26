import type { Target } from "@notes/contract";
import { say } from "@notes/words";
import { button, icon, iconButton, isOpen, make, menuKey, popover } from "./dom";

export interface SharePayload {
  readonly title: string;
  readonly text: string;
  readonly plainText: string;
  /** The same words for an agent, which also hears where a file lies. */
  readonly forAgent: string;
}

function targetRow(
  target: Target,
  choose: (target: Target, immediate: boolean) => void,
): HTMLElement {
  const { name, about, session, doing } = target;
  const row = make("div", "target-row");
  const main = button("target-main");
  const badge = make("span", "target-badge");
  badge.classList.toggle("dosi", !session);
  badge.append(icon(session ? "terminal" : "dosi"));
  const info = make("span", "target-info");
  info.append(make("span", "target-name clip", name), make("span", "target-sub clip", about));
  main.append(badge, info);
  if (doing !== "nothing") main.append(make("span", `target-dot ${doing}`));
  main.addEventListener("click", () => choose(target, false));
  const send = iconButton("sign target-now", "send", say("Send now to {name}", { name }));
  send.addEventListener("click", () => choose(target, true));
  row.append(main, send);
  return row;
}

function newSessionRow(start: () => void): HTMLElement {
  const row = button("target-main new-session");
  const badge = make("span", "target-badge");
  badge.append(icon("plus"));
  const info = make("span", "target-info");
  info.append(
    make("span", "target-name clip", say("New session…")),
    make("span", "target-sub clip", say("Start an agent in Chat, then choose it here.")),
  );
  row.append(badge, info, icon("after"));
  row.addEventListener("click", start);
  return row;
}

/** Who can get the words. A press begins a message in the chat, and the key beside it sends them at once. */
export function targetSection(
  heading: string,
  targets: readonly Target[],
  choose: (target: Target, immediate: boolean) => void,
  newSession?: () => void,
): HTMLElement {
  const list = make("div", "target-list");
  list.append(...targets.map((target) => targetRow(target, choose)));
  if (newSession) list.insertBefore(newSessionRow(newSession), list.children.item(1));
  if (!list.childElementCount)
    list.append(make("p", "pop-empty", say("No open sessions right now.")));
  const section = make("div", "pop-section");
  section.append(make("div", "pop-heading", heading), list);
  return section;
}

interface Hooks {
  getPayload(scope: "note" | "selection"): SharePayload;
  hasSelection(): boolean;
  /** Who can be asked, unless this app opens no chats. */
  targets(): readonly Target[] | undefined;
  newSession?: (() => void) | undefined;
  hasInk(): boolean;
  inkOnly(): boolean;
  saveInk(): void;
  sendToTarget(target: Target, payload: SharePayload, immediate: boolean): void;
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

  refresh(): void {
    if (isOpen(this.root)) this.render();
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

    const targets = this.hooks.targets();
    const inkOnly = this.scope === "note" && this.hooks.inkOnly();
    if (!inkOnly && targets) {
      const choose = (target: Target, immediate: boolean) => {
        const payload = this.hooks.getPayload(this.scope);
        this.root.hidePopover();
        this.hooks.sendToTarget(target, payload, immediate);
      };
      const { newSession } = this.hooks;
      parts.push(
        targetSection(say("Send to agent"), targets, choose, newSession),
        make("hr", "rule"),
      );
    }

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
