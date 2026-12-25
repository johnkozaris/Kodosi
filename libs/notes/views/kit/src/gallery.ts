import type { Artwork } from "@notes/contract";
import { say } from "@notes/words";
import { button, icon, isOpen, label, make, pickerHeading, popover } from "./dom";
import { type Asking, QuestionForm, type QuestionHooks } from "./question";

interface Hooks extends QuestionHooks {
  /** The drawing at the caret, and whether an agent sketched in it. */
  drawing(): { readonly surface: string | undefined; readonly sketched: boolean };
  /** The pictures on the canvases of the person, and what one of them holds. */
  pictures(): Promise<readonly Artwork[] | undefined>;
  picture(id: string): Promise<string | undefined>;
  place(surface: string | undefined, item: Artwork, data: string | undefined): void;
  remove(surface: string): void;
  ask(asking: Asking, sketch: string | undefined): void;
}

export function isSketch(name: string): boolean {
  return /\.ink\.svg$/i.test(name);
}

/** Where the person asks an agent about the note, and takes in what an agent drew. */
export class Gallery {
  readonly root = popover("notes-gallery", say("AI agents"), () => void this.open(), "gallery");
  readonly trigger = button("tool gallery-btn");
  private readonly form: QuestionForm;
  private readonly list = make("div", "target-list");
  private readonly hooks: Hooks;
  private surface: string | undefined;
  private sketched = false;
  private opening = 0;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.form = new QuestionForm(
      hooks,
      (asking) => {
        this.root.hidePopover();
        hooks.ask(asking, this.surface);
      },
      () => this.root.hidePopover(),
    );
    const name = say("AI agents");
    label(this.trigger, name);
    const mark = make("span", "agent-mark");
    const badge = icon("agent");
    badge.setAttribute("viewBox", "4 4 16 16");
    mark.append(icon("brand"), badge);
    this.trigger.append(mark, make("span", "gallery-label", name));
    this.trigger.setAttribute("popovertarget", this.root.id);
    this.trigger.setAttribute("aria-haspopup", "dialog");
    this.trigger.addEventListener("pointerdown", (event) => {
      // Android WebView can reopen the keyboard over wet ink if the editor keeps the caret.
      if (event.pointerType !== "mouse" && getSelection()?.isCollapsed)
        this.trigger.focus({ preventScroll: true });
    });
    this.trigger.addEventListener("mousedown", (event) => event.preventDefault());
    this.root.addEventListener("beforetoggle", (event) => {
      this.trigger.setAttribute("aria-expanded", String(event.newState === "open"));
    });
    this.root.addEventListener("toggle", () => {
      if (!isOpen(this.root)) this.root.replaceChildren();
      else if (matchMedia("(pointer: fine)").matches) this.form.focus();
    });
  }

  /** Others can be asked now. */
  refresh(): void {
    if (isOpen(this.root)) this.form.draw();
  }

  private async open(): Promise<void> {
    const opening = ++this.opening;
    ({ surface: this.surface, sketched: this.sketched } = this.hooks.drawing());
    this.form.open();
    this.list.replaceChildren();
    this.root.replaceChildren(
      pickerHeading(this.root),
      this.form.root,
      make("hr", "rule"),
      make("div", "pop-heading", say("From canvas")),
      this.list,
    );
    this.root.setAttribute("aria-busy", "true");
    const items = await this.hooks.pictures();
    if (opening !== this.opening) return;
    this.root.removeAttribute("aria-busy");
    this.list.replaceChildren(...this.rows(items ?? []));
  }

  private rows(items: readonly Artwork[]): HTMLElement[] {
    const rows = items.map((item) => this.row(item));
    if (!rows.length) {
      const nothing = say("Sketches and pictures from your chats appear here.");
      rows.push(make("p", "pop-empty", nothing));
    }
    const { surface } = this;
    if (this.sketched && surface) {
      const remove = button("target-main danger", say("Remove sketch"));
      remove.addEventListener("click", () => {
        this.root.hidePopover();
        this.hooks.remove(surface);
      });
      rows.push(remove);
    }
    return rows;
  }

  private row(item: Artwork): HTMLElement {
    const sketch = isSketch(item.name);
    const main = button("target-main");
    const badge = make("span", "target-badge");
    badge.append(icon(sketch ? "pen" : "file"));
    const info = make("span", "target-info");
    info.append(
      make("span", "target-name clip", item.name.replace(/\.ink\.svg$/i, "")),
      make("span", "target-sub clip", `${item.source} · ${say("Insert")}`),
    );
    main.append(badge, info);
    main.addEventListener("click", () => void this.take(item));
    if (!sketch || !this.sketched) return main;
    const pair = make("div", "target-row");
    pair.setAttribute("role", "group");
    pair.setAttribute("aria-label", item.name);
    const replace = button("sketch-replace", say("Replace sketch"));
    replace.addEventListener("click", () => void this.take(item, true));
    pair.append(main, replace);
    return pair;
  }

  private async take(item: Artwork, replaces = false): Promise<void> {
    const { opening, surface } = this;
    if (this.root.hasAttribute("aria-busy")) return;
    this.root.setAttribute("aria-busy", "true");
    const data = await this.hooks.picture(item.id);
    if (opening !== this.opening || !isOpen(this.root)) return;
    this.root.hidePopover();
    // A sketch gets a place of its own, unless it takes that of another one.
    this.hooks.place(isSketch(item.name) && !replaces ? undefined : surface, item, data);
  }
}
