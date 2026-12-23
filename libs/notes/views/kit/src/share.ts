import { say } from "@notes/words";
import { button, icon, iconButton, isOpen, make, menuKey, popover } from "./dom";

export interface ShareTarget {
  readonly id: string;
  readonly name: string;
  readonly subtitle?: string | undefined;
  readonly kind?: "dosi" | "session" | undefined;
  readonly state?: "working" | "waiting" | "done" | "idle" | undefined;
  readonly draftOnly?: boolean;
}

export interface SharePayload {
  readonly title: string;
  readonly text: string;
  readonly plainText: string;
  readonly immediate?: boolean | undefined;
  readonly ink?: string | undefined;
}

export function targetSection(
  heading: string,
  targets: readonly ShareTarget[],
  choose: (target: ShareTarget, immediate: boolean) => void,
  options: { draftOnly?: boolean; newSession?: (() => void) | undefined } = {},
): HTMLElement {
  const section = make("div", "pop-section");
  section.append(make("div", "pop-heading", heading));
  if (!targets.length && !options.newSession) {
    section.append(
      make(
        "p",
        "pop-empty",
        options.draftOnly
          ? say("Sign in to Kodosi on this device and a computer to use agent chats.")
          : say("No open sessions right now."),
      ),
    );
    return section;
  }

  const list = make("div", "target-list");
  for (const target of targets) {
    const row = make("div", "target-row");
    const main = button("target-main");
    const badge = make("span", "target-badge");
    const dosi = target.kind === "dosi";
    badge.classList.toggle("dosi", dosi);
    badge.append(icon(dosi ? "dosi" : "terminal"));
    const info = make("span", "target-info");
    info.append(make("span", "target-name clip", target.name));
    if (target.subtitle) info.append(make("span", "target-sub clip", target.subtitle));
    main.append(badge, info);
    if (target.state && target.state !== "idle")
      main.append(make("span", `target-dot ${target.state}`));
    main.addEventListener("click", () => choose(target, false));

    row.append(main);
    if (options.draftOnly || target.draftOnly) main.append(icon("after"));
    else {
      const send = iconButton(
        "sign target-now",
        "send",
        say("Send now to {name}", { name: target.name }),
      );
      send.addEventListener("click", () => choose(target, true));
      row.append(send);
    }
    list.append(row);
  }
  if (options.newSession) {
    const start = button("target-main new-session");
    const badge = make("span", "target-badge");
    badge.append(icon("plus"));
    const info = make("span", "target-info");
    info.append(
      make("span", "target-name clip", say("New session…")),
      make("span", "target-sub clip", say("Start an agent in Chat, then choose it here.")),
    );
    start.append(badge, info, icon("after"));
    start.addEventListener("click", options.newSession);
    list.insertBefore(start, list.children.item(1));
  }
  section.append(list);
  return section;
}

interface Hooks {
  getPayload(scope: "note" | "selection"): SharePayload;
  hasSelection(): boolean;
  targets(): readonly ShareTarget[] | undefined;
  newSession?: (() => void) | undefined;
  hasInk(): boolean;
  inkOnly(): boolean;
  saveInk(): void;
  sendToTarget(target: ShareTarget, payload: SharePayload): void;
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
      parts.push(
        targetSection(
          say("Send to agent"),
          targets,
          (target, immediate) => {
            const payload = this.hooks.getPayload(this.scope);
            this.root.hidePopover();
            this.hooks.sendToTarget(target, { ...payload, immediate });
          },
          { newSession: this.hooks.newSession },
        ),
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
