import { button, element } from "@documents/client";
import { Check, createElement, type IconNode } from "lucide";
import { composingKey } from "./keyboard";

const TIP_DELAY = 450;
const TIP_WARM = 600;
const GAP = 6;

export function decorativeIcon(node: IconNode): SVGElement {
  return createElement(node, { "aria-hidden": "true" });
}

function viewOf(part: HTMLElement): HTMLElement {
  return part.closest<HTMLElement>(".document-view") ?? document.body;
}

function place(box: HTMLElement, anchor: HTMLElement, align: "start" | "end" | "middle"): void {
  const view = window.visualViewport;
  const x = (view?.offsetLeft ?? 0) + GAP;
  const y = (view?.offsetTop ?? 0) + GAP;
  const width = Math.max(0, (view?.width ?? window.innerWidth) - 2 * GAP);
  const height = Math.max(0, (view?.height ?? window.innerHeight) - 2 * GAP);
  box.style.setProperty("--bar-width", `${width}px`);
  box.style.setProperty("--bar-height", `${height}px`);
  const room = anchor.getBoundingClientRect();
  const w = box.offsetWidth;
  const h = box.offsetHeight;
  const below = room.bottom + GAP;
  const top = below + h <= y + height ? below : room.top - GAP - h;
  const left =
    align === "start"
      ? room.left
      : align === "end"
        ? room.right - w
        : room.left + (room.width - w) / 2;
  box.style.top = `${Math.max(y, Math.min(top, y + height - h))}px`;
  box.style.left = `${Math.max(x, Math.min(left, x + width - w))}px`;
}

let tip: HTMLElement | undefined;
let tipTimer = 0;
let tipClosed = -Infinity;

function hideTip(): void {
  clearTimeout(tipTimer);
  tipTimer = 0;
  if (tip) {
    tip.remove();
    tip = undefined;
    tipClosed = performance.now();
  }
  stopIfIdle();
}

export function giveTip(over: HTMLElement, label: string, shortcut?: string): void {
  over.ariaLabel = label;
  over.addEventListener("pointerenter", (event) => {
    if (event.pointerType === "touch" || over.ariaExpanded === "true") return;
    hideTip();
    listen();
    const warm = performance.now() - tipClosed < TIP_WARM;
    tipTimer = window.setTimeout(
      () => {
        tipTimer = 0;
        if (!over.checkVisibility()) {
          stopIfIdle();
          return;
        }
        tip = element("div", "bar-tip", label);
        tip.dataset.instant = String(warm);
        if (shortcut) tip.append(element("kbd", "", shortcut));
        viewOf(over).append(tip);
        place(tip, over, "middle");
      },
      warm ? 0 : TIP_DELAY,
    );
  });
  over.addEventListener("pointerleave", hideTip);
}

interface Open {
  box: HTMLElement;
  anchor: HTMLElement;
  align: "start" | "end";
}

const opened: Open[] = [];
let listening: AbortController | undefined;

function stopIfIdle(): void {
  if (opened.length || tipTimer || tip) return;
  listening?.abort();
  listening = undefined;
}

function closeTop(): void {
  const top = opened.pop();
  if (!top) return;
  top.box.remove();
  top.anchor.ariaExpanded = "false";
  hideTip();
}

function closeOver(node: Node | null): void {
  const holder = opened.findLastIndex(
    ({ box, anchor }) => node !== null && (box.contains(node) || anchor.contains(node)),
  );
  while (opened.length > holder + 1) closeTop();
}

export function closePopover(): void {
  hideTip();
  while (opened.length > 0) closeTop();
}

const outside = (event: PointerEvent) => {
  hideTip();
  closeOver(event.target as Node);
};

const escape = (event: KeyboardEvent) => {
  if (event.key !== "Escape" || composingKey(event)) return;
  hideTip();
  const top = opened.at(-1);
  if (!top) return;
  event.preventDefault();
  event.stopPropagation();
  closeFrom(top.anchor);
};

export function reposition(): void {
  hideTip();
  for (const { box, anchor, align } of opened) place(box, anchor, align);
}

function listen(): void {
  if (listening) return;
  listening = new AbortController();
  const signal = listening.signal;
  document.addEventListener("pointerdown", outside, { capture: true, signal });
  document.addEventListener("keydown", escape, { capture: true, signal });
  window.addEventListener("resize", reposition, { signal });
  window.visualViewport?.addEventListener("resize", reposition, { signal });
  window.visualViewport?.addEventListener("scroll", reposition, { signal });
  window.addEventListener("blur", closePopover, { signal });
}

export function openPopover(
  anchor: HTMLElement,
  content: HTMLElement,
  options: { align?: "start" | "end"; kind: "menu" | "panel" },
): void {
  closeOver(anchor);
  hideTip();
  const box = element("div", `bar-popover bar-${options.kind}`, content);
  box.addEventListener("mousedown", (event) => {
    if (!(event.target as HTMLElement).closest("input")) event.preventDefault();
  });
  viewOf(anchor).append(box);
  const align = options.align ?? "start";
  place(box, anchor, align);
  anchor.ariaExpanded = "true";
  listen();
  opened.push({ box, anchor, align });
}

export function closeFrom(anchor: HTMLElement): void {
  const at = opened.findIndex((open) => open.anchor === anchor);
  if (at < 0) return;
  const focused = opened.some(({ box }, i) => i >= at && box.contains(document.activeElement));
  while (opened.length > at) closeTop();
  if (focused) anchor.focus({ preventScroll: true });
}

export type MenuEntry =
  | {
      label: string;
      icon?: IconNode;
      hint?: string;
      checked?: boolean;
      disabled?: boolean;
      look?: Partial<CSSStyleDeclaration>;
      run(): void;
    }
  | "separator";

export function attachMenu(
  key: HTMLButtonElement,
  entries: () => readonly MenuEntry[],
  align: "start" | "end" = "start",
): void {
  key.ariaHasPopup = "menu";
  key.ariaExpanded = "false";
  const open = (focus?: "current" | "first" | "last") => {
    const { list, items } = menuOf(entries(), () => closeFrom(key));
    list.ariaLabel = key.ariaLabel;
    openPopover(key, list, { kind: "menu", align });
    if (!focus) return;
    const selected = focus === "current" && items.find((item) => item.ariaChecked === "true");
    const target = selected || (focus === "last" ? items.at(-1) : items[0]);
    (target ?? list).focus();
  };
  key.addEventListener("click", (event) => {
    if (key.ariaExpanded === "true") closeFrom(key);
    else open(event.detail === 0 ? "current" : undefined);
  });
  key.addEventListener("keydown", (event) => {
    if (composingKey(event)) return;
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    event.stopPropagation();
    if (key.ariaExpanded === "true") closeFrom(key);
    open(event.key === "ArrowUp" ? "last" : "first");
  });
}

function menuOf(entries: readonly MenuEntry[], done: () => void) {
  const list = element("div", "");
  list.role = "menu";
  list.tabIndex = -1;
  const items: HTMLButtonElement[] = [];
  const icons = entries.some((entry) => entry !== "separator" && entry.icon);
  for (const entry of entries) {
    if (entry === "separator") {
      list.append(element("div", "bar-menu-separator"));
      continue;
    }
    const { checked } = entry;
    const item = list.appendChild(button("bar-menu-item"));
    item.tabIndex = -1;
    item.role = checked === undefined ? "menuitem" : "menuitemradio";
    item.disabled = entry.disabled ?? false;
    if (!item.disabled) items.push(item);
    const part = (kind: string, icon: IconNode | undefined | false) =>
      element("span", `bar-menu-${kind}`, ...(icon ? [decorativeIcon(icon)] : []));
    if (icons) item.append(part("icon", entry.icon));
    const label = item.appendChild(element("span", "bar-menu-label", entry.label));
    Object.assign(label.style, entry.look ?? {});
    if (entry.hint) item.append(element("span", "bar-menu-hint", entry.hint));
    if (checked !== undefined) {
      item.ariaChecked = String(checked);
      item.append(part("check", checked && Check));
    }
    item.addEventListener("click", () => {
      done();
      entry.run();
    });
  }
  list.addEventListener("keydown", (event) => {
    if (composingKey(event)) return;
    if (event.key === "Tab") {
      done();
      return;
    }
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    event.stopPropagation();
    if (!items.length) return;
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "Home") items[0]?.focus();
    else if (event.key === "End") items.at(-1)?.focus();
    else if (event.key === "ArrowUp") items.at(at <= 0 ? -1 : at - 1)?.focus();
    else items[(at + 1) % items.length]?.focus();
  });
  return { list, items };
}

export function focusFirst(content: HTMLElement): void {
  const selected = content.querySelector<HTMLElement>("[aria-checked='true']:enabled");
  (selected ?? content.querySelector<HTMLElement>("input:enabled, button:enabled"))?.focus();
}
