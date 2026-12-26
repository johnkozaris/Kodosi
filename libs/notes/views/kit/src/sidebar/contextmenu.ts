import type { Target } from "@notes/contract";
import { composingKey, type IconName, make, menuKey, moveFocus } from "../dom";
import { targetSection } from "../share";

export interface ContextAction {
  readonly icon: IconName;
  readonly label: string;
  readonly danger?: boolean | undefined;
  run(): void;
}

interface ContextMenuRequest {
  readonly source?: HTMLElement | undefined;
  readonly x: number;
  readonly y: number;
  readonly heading: string;
  readonly targets: readonly Target[] | undefined;
  readonly onSend: (target: Target, immediate: boolean) => void;
  readonly actions: readonly ContextAction[];
}

export class ContextMenu {
  readonly root = make("div", "ctx-menu");
  private source: HTMLElement | undefined;
  private readonly onToggle: () => void;
  private readonly onOutside = (event: PointerEvent) => {
    if (!this.open) return;
    if (
      event.target instanceof Node &&
      (this.root.contains(event.target) || this.source?.contains(event.target))
    )
      return;
    this.hide(false);
  };
  private readonly onKey = (event: KeyboardEvent) => {
    if (!this.open || composingKey(event)) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      this.hide();
      return;
    }
    if (!this.source) return;
    if (event.key === "Tab") {
      this.hide();
      return;
    }
    moveFocus(event, this.root, "button");
  };
  private readonly onClose = () => this.hide();

  constructor(onToggle: () => void) {
    this.onToggle = onToggle;
    this.root.hidden = true;
    this.root.setAttribute("role", "menu");
    this.root.addEventListener("contextmenu", (e) => e.preventDefault());
    this.root.addEventListener("mousedown", (e) => e.preventDefault());
    // Before the key does its work, so that a menu that this opens stays.
    this.root.addEventListener(
      "click",
      ({ target }) => {
        if (target instanceof Element && target.closest("button")) this.hide();
      },
      true,
    );
    document.addEventListener("pointerdown", this.onOutside, true);
    document.addEventListener("keydown", this.onKey, true);
    addEventListener("blur", this.onClose);
    addEventListener("resize", this.onClose);
  }

  get open(): boolean {
    return !this.root.hidden;
  }

  show(req: ContextMenuRequest): void {
    if (req.source && req.source === this.source) {
      this.hide();
      return;
    }
    const parts: HTMLElement[] = [];

    if (req.targets)
      parts.push(targetSection(req.heading, req.targets, req.onSend), make("hr", "rule"));
    const actions = make("div", "pop-section");
    for (const { icon, label, danger, run } of req.actions)
      actions.append(menuKey(icon, label, run, danger ? "danger" : ""));
    parts.push(actions);

    this.source?.setAttribute("aria-expanded", "false");
    this.source = req.source;
    this.source?.setAttribute("aria-expanded", "true");
    this.root.replaceChildren(...parts);
    for (const key of this.root.querySelectorAll("button")) key.setAttribute("role", "menuitem");
    this.root.hidden = false;

    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const w = this.root.offsetWidth;
    const h = this.root.offsetHeight;

    const flipX = req.x + w > vw - 10;
    const flipY = req.y + h > vh - 10;
    const left = Math.max(8, Math.min(vw - w - 8, flipX ? req.x - w : req.x));
    const top = Math.max(8, Math.min(vh - h - 8, flipY ? req.y - h : req.y));

    this.root.style.left = `${left}px`;
    this.root.style.top = `${top}px`;
    this.root.style.transformOrigin = `${flipY ? "bottom" : "top"} ${flipX ? "right" : "left"}`;
    if (this.source) this.root.querySelector("button")?.focus({ preventScroll: true });
    this.onToggle();
  }

  hide(returnFocus = true): void {
    if (!this.open) return;
    this.root.hidden = true;
    this.source?.setAttribute("aria-expanded", "false");
    if (returnFocus) this.source?.focus({ preventScroll: true });
    this.source = undefined;
    this.onToggle();
  }
}
