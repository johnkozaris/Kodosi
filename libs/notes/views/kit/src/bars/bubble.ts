import { say } from "@notes/words";
import { button, iconButton, label, make } from "../dom";
import { type InlineFormat, inlineKeys } from "../page/formats";
import { mark } from "../signs";

/** The keys that float over selected words. */
export class SelectionBubble {
  readonly root = make("div", "bubble");

  constructor(onInline: (fmt: InlineFormat) => void, onCopy: () => void, onAsk: () => void) {
    this.root.hidden = true;
    this.root.setAttribute("role", "toolbar");
    this.root.setAttribute("aria-label", say("Formatting"));

    const copy = iconButton("bubble-btn", "copy", say("Copy"));
    copy.addEventListener("click", onCopy);
    const ask = button("bubble-btn");
    ask.append(mark());
    label(ask, say("Ask about this part"));
    ask.addEventListener("click", onAsk);
    this.root.append(...inlineKeys("bubble-btn", onInline), make("span", "bubble-sep"), copy, ask);
  }

  position(rect: DOMRect | undefined, container: HTMLElement): void {
    if (!rect || (rect.width === 0 && rect.height === 0)) {
      this.root.hidden = true;
      return;
    }
    const hostRect = container.getBoundingClientRect();
    this.root.hidden = false;
    const width = this.root.offsetWidth;
    const left = Math.max(
      12,
      Math.min(hostRect.width - width - 12, rect.left - hostRect.left + rect.width / 2 - width / 2),
    );
    const top = Math.max(8, rect.top - hostRect.top - this.root.offsetHeight - 6);
    this.root.style.left = `${left}px`;
    this.root.style.top = `${top}px`;
  }

  hide(): void {
    this.root.hidden = true;
  }
}
