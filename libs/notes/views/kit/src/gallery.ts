import type { Artwork, ToView } from "@notes/contract";
import { say } from "@notes/words";
import { button, type IconName, icon, iconButton, label, make, pickerHeading } from "./dom";
import { type SharePayload, type ShareTarget, targetSection } from "./share";

interface InkReference {
  selected: boolean;
  load(): Promise<string>;
}

export interface AskSubmission {
  readonly target: ShareTarget;
  readonly text: string;
  readonly sketch: boolean;
  readonly ink?: string | undefined;
  readonly surface?: string | undefined;
}

interface Hooks {
  target(): { surface: string | undefined; replace: boolean };
  request(number: number, id?: string): void;
  place(surface: string | undefined, item: Artwork, data: string | null): void;
  remove(surface: string): void;
  selectedText(): string;
  noteText(): string;
  targets(): readonly ShareTarget[];
  reference(): InkReference | undefined;
  newSession?: (() => void) | undefined;
  ask?: ((submission: AskSubmission) => Promise<boolean>) | undefined;
  draft?: ((target: ShareTarget, payload: SharePayload) => Promise<boolean>) | undefined;
}

export function isSketch(name: string): boolean {
  return /\.ink\.svg$/i.test(name);
}

export class Gallery {
  readonly root = make("div", "popover gallery");
  readonly trigger = button("tool gallery-btn");
  private readonly hooks: Hooks;
  private request = 0;
  private selected: { item: Artwork; replace: boolean } | undefined;
  private updateChats: (() => void) | undefined;
  private surface: string | undefined;
  private replace = false;
  private lastTargetId: string | undefined;
  private canvasSlot: HTMLElement | undefined;
  private readonly name = say("AI agents");
  private waiting: ReturnType<typeof setTimeout> | undefined;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    label(this.trigger, this.name);
    const mark = make("span", "agent-mark");
    const badge = icon("agent");
    badge.setAttribute("viewBox", "4 4 16 16");
    mark.append(icon("brand"), badge);
    this.trigger.append(mark, make("span", "gallery-label", this.name));
    this.root.id = "notes-gallery";
    this.root.popover = "auto";
    this.root.setAttribute("role", "dialog");
    this.root.setAttribute("aria-label", this.name);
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
      if (event.newState === "closed") {
        clearTimeout(this.waiting);
        this.request++;
        this.selected = undefined;
        this.updateChats = undefined;
        this.canvasSlot = undefined;
        this.root.removeAttribute("aria-busy");
        return;
      }
      const { surface, replace } = this.hooks.target();
      this.surface = surface;
      this.replace = replace;
      this.browse();
    });
    this.root.addEventListener("toggle", () => {
      if (!this.root.matches(":popover-open")) this.root.replaceChildren();
    });
  }

  private browse(): void {
    this.updateChats = undefined;
    this.canvasSlot = undefined;
    this.root.setAttribute("aria-label", this.name);
    if (this.hooks.ask) {
      this.openQuickAsk();
      return;
    }
    this.root.replaceChildren(pickerHeading(this.root));
    if (this.hooks.draft) {
      const selection = this.hooks.selectedText();
      const reference = this.hooks.reference();
      const selected = !!selection || reference?.selected;
      const action = (glyph: IconName, title: string, note?: () => string) => {
        const key = button("share-action agent-action");
        key.append(icon(glyph), make("span", "", title), icon("after"));
        key.addEventListener("click", () => this.compose(title, reference, note?.()));
        return key;
      };
      this.root.append(
        action("ask", selected ? say("Send selection to agent") : say("Send note to agent"), () =>
          selected ? selection : this.hooks.noteText(),
        ),
        action("pen", say("Ask for a sketch")),
        make("hr", "rule"),
      );
    }
    this.fetch();
  }

  refresh(): void {
    this.updateChats?.();
  }

  /**
   * One-step Ask flow: opens directly with page/selected ink auto-attached,
   * remembered target selected, optional prompt and sketch chip, sending in place
   * so the user keeps writing without switching views.
   */
  private openQuickAsk(): void {
    const ask = this.hooks.ask;
    if (!ask) return;
    const selection = this.hooks.selectedText();
    const reference = this.hooks.reference();
    const noteText = selection || this.hooks.noteText();

    const form = make("div", "sketch-request quick-ask");
    const targetRow = make("div", "ask-targets");
    const words = document.createElement("textarea");
    words.placeholder = say("Ask about your note or ink…");
    label(words, words.placeholder);
    words.rows = 2;
    words.maxLength = 4000;
    if (!reference && noteText) words.value = noteText;

    const status = make("div", "pop-empty");
    status.setAttribute("role", "status");

    let chosenTarget: ShareTarget | undefined;
    let includeInk = !!reference;
    let wantSketch = false;
    let loadingInk = false;
    let submitting = false;
    let ink: string | undefined;

    const pickDefaultTarget = (targets: readonly ShareTarget[]): ShareTarget | undefined => {
      if (!targets.length) return undefined;
      if (this.lastTargetId) {
        const saved = targets.find((t) => t.id === this.lastTargetId && !t.draftOnly);
        if (saved) return saved;
      }
      return targets.find((t) => !t.draftOnly) ?? targets[0];
    };

    const askBtn = button("ask-submit primary", say("Ask"));
    const draftBtn = this.hooks.draft
      ? button("ask-submit ghost", say("Draft in chat"))
      : undefined;
    const sketchChip = button("ask-chip");
    sketchChip.setAttribute("aria-pressed", "false");
    sketchChip.append(icon("pen"), make("span", "", say("Ask for a sketch")));

    const syncButtons = () => {
      const hasContent =
        (includeInk && !!ink) || !!words.value.trim() || (!includeInk && !!noteText.trim());
      const canAsk =
        !!chosenTarget && !chosenTarget.draftOnly && hasContent && !submitting && !loadingInk;
      const canDraft = !!chosenTarget && hasContent && !submitting && !loadingInk;
      askBtn.disabled = !canAsk;
      if (draftBtn) draftBtn.disabled = !canDraft;
      words.disabled = submitting;
      sketchChip.disabled = submitting;
    };

    const renderTargets = () => {
      const targets = this.hooks.targets();
      if (!chosenTarget || !targets.some((t) => t.id === chosenTarget?.id)) {
        chosenTarget = pickDefaultTarget(targets);
      }
      targetRow.replaceChildren();
      for (const target of targets) {
        const chip = button("ask-target-chip");
        const active = target.id === chosenTarget?.id;
        chip.setAttribute("aria-pressed", String(active));
        chip.append(
          icon(target.kind === "dosi" ? "dosi" : "terminal"),
          make("span", "ask-target-name", target.name),
        );
        chip.addEventListener("click", () => {
          chosenTarget = target;
          this.lastTargetId = target.id;
          renderTargets();
        });
        targetRow.append(chip);
      }
      if (this.hooks.newSession) {
        const plus = iconButton("ask-target-chip new-session", "plus", say("New chat"));
        plus.addEventListener("click", () => this.hooks.newSession?.());
        targetRow.append(plus);
      }
      syncButtons();
    };

    sketchChip.addEventListener("click", () => {
      if (submitting) return;
      wantSketch = !wantSketch;
      sketchChip.setAttribute("aria-pressed", String(wantSketch));
      words.placeholder = wantSketch
        ? say("What should the agent draw?")
        : say("Ask about your note or ink…");
      label(words, words.placeholder);
      syncButtons();
    });

    words.addEventListener("input", syncButtons);

    form.append(targetRow, words);

    const chips = make("div", "ask-chips");
    let preview: HTMLImageElement | undefined;
    if (reference) {
      const inkChip = button("ask-chip");
      inkChip.setAttribute("aria-pressed", "true");
      inkChip.append(
        icon("checked"),
        make(
          "span",
          "",
          reference.selected ? say("Include selected ink") : say("Include page ink"),
        ),
      );
      preview = document.createElement("img");
      preview.alt = say("Ink");
      preview.className = "ask-ink-preview";
      preview.hidden = true;

      const loadInk = async () => {
        if (ink || loadingInk) return;
        loadingInk = true;
        syncButtons();
        try {
          const png = await reference.load();
          if (!png || png.length > 4 * 1024 * 1024) throw new Error();
          if (!form.isConnected) return;
          ink = png;
          if (preview) {
            preview.src = `data:image/png;base64,${ink}`;
            preview.hidden = !includeInk;
          }
          status.textContent = "";
        } catch {
          if (includeInk) status.textContent = say("Could not attach {name}", { name: say("Ink") });
        } finally {
          loadingInk = false;
          syncButtons();
        }
      };

      inkChip.addEventListener("click", () => {
        if (submitting) return;
        includeInk = !includeInk;
        inkChip.setAttribute("aria-pressed", String(includeInk));
        inkChip.firstChild?.replaceWith(icon(includeInk ? "checked" : "checkbox"));
        if (preview) preview.hidden = !includeInk || !ink;
        status.textContent = "";
        syncButtons();
        if (includeInk && !ink) void loadInk();
      });
      chips.append(inkChip);
      void loadInk();
    }
    chips.append(sketchChip);
    form.append(chips);
    if (preview) form.append(preview);

    const buildMessage = (): string => {
      const typed = words.value.trim();
      const context =
        includeInk && noteText.trim() && !typed.includes(noteText.trim()) ? noteText.trim() : "";
      const parts: string[] = [];
      if (wantSketch) parts.push(say("Make a sketch for Notes and show it on the canvas."));
      if (typed) parts.push(typed);
      else if (context) parts.push(context);
      else if (includeInk) parts.push(say("Read my handwritten note."));
      if (typed && context) parts.push(context);
      return parts.join("\n\n");
    };

    askBtn.addEventListener("click", async () => {
      const target = chosenTarget;
      if (!target || target.draftOnly || submitting || loadingInk) return;
      const text = buildMessage();
      if (!text && !(includeInk && ink)) return;
      submitting = true;
      this.lastTargetId = target.id;
      syncButtons();
      try {
        const ok = await ask({
          target,
          text: text || say("Read my handwritten note."),
          sketch: wantSketch,
          ...(includeInk && ink ? { ink } : {}),
          ...(this.surface ? { surface: this.surface } : {}),
        });
        if (!form.isConnected) return;
        if (ok) {
          this.root.hidePopover();
        } else {
          status.textContent = say("Could not open the chat with {name}.", { name: target.name });
          submitting = false;
          syncButtons();
        }
      } catch {
        if (!form.isConnected) return;
        status.textContent = say("Could not open the chat with {name}.", { name: target.name });
        submitting = false;
        syncButtons();
      }
    });

    if (draftBtn && this.hooks.draft) {
      const draft = this.hooks.draft;
      draftBtn.addEventListener("click", async () => {
        const target = chosenTarget;
        if (!target || submitting || loadingInk) return;
        const text = buildMessage();
        if (!text && !(includeInk && ink)) return;
        submitting = true;
        this.lastTargetId = target.id;
        syncButtons();
        const ok = await draft(target, {
          title: wantSketch ? say("Ask for a sketch") : this.name,
          text: text || say("Read my handwritten note."),
          plainText: text || say("Read my handwritten note."),
          immediate: false,
          ...(includeInk && ink ? { ink } : {}),
        });
        if (!form.isConnected) return;
        if (ok) this.root.hidePopover();
        else {
          status.textContent = say("Could not open the chat with {name}.", { name: target.name });
          submitting = false;
          syncButtons();
        }
      });
    }

    const footer = make("div", "ask-footer");
    footer.append(askBtn, ...(draftBtn ? [draftBtn] : []));
    form.append(status, footer);

    const canvasSlot = make("div", "gallery-canvas");
    this.canvasSlot = canvasSlot;

    this.updateChats = renderTargets;
    renderTargets();

    this.root.replaceChildren(
      pickerHeading(this.root),
      form,
      make("hr", "rule"),
      make("div", "pop-section", say("From canvas")),
      canvasSlot,
    );
    if (matchMedia("(pointer: fine)").matches) words.focus({ preventScroll: true });
    this.fetch();
  }

  private compose(title: string, reference: InkReference | undefined, note?: string): void {
    const draft = this.hooks.draft;
    if (!draft || this.selected) return;
    this.request++;
    clearTimeout(this.waiting);
    this.root.removeAttribute("aria-busy");
    this.root.setAttribute("aria-label", title);
    const heading = pickerHeading(this.root);
    const back = iconButton("tool", "before", this.name);
    back.addEventListener("click", () => this.browse());
    heading.prepend(back);
    const words = document.createElement("textarea");
    const sketch = note === undefined;
    words.placeholder = sketch ? say("What should the agent draw?") : say("Add a message");
    label(words, words.placeholder);
    if (sketch) words.maxLength = 2000;
    else words.value = note;
    words.rows = note ? 4 : 3;
    const form = make("div", "sketch-request");
    const chats = make("div", "sketch-chats");
    const status = make("div", "pop-empty");
    status.setAttribute("role", "status");
    let include = false;
    let loading = false;
    let opening = false;
    let ink: string | undefined;
    const refresh = () => {
      const disabled = opening || (include ? !ink : !words.value.trim());
      for (const key of chats.querySelectorAll("button"))
        key.disabled = key.classList.contains("new-session") ? opening : disabled;
      words.disabled = opening;
      back.disabled = opening;
    };
    words.addEventListener("input", refresh);
    form.append(words);
    if (reference) {
      const key = button("sketch-reference");
      key.setAttribute("aria-pressed", "false");
      key.append(
        icon("checkbox"),
        make(
          "span",
          "",
          reference.selected ? say("Include selected ink") : say("Include page ink"),
        ),
      );
      const preview = document.createElement("img");
      preview.alt = say("Ink");
      preview.hidden = true;
      key.addEventListener("click", async () => {
        if (opening) return;
        include = !include;
        key.setAttribute("aria-pressed", String(include));
        key.firstChild?.replaceWith(icon(include ? "checked" : "checkbox"));
        preview.hidden = !include || !ink;
        status.textContent = "";
        refresh();
        if (!include || ink || loading) return;
        loading = true;
        try {
          const png = await reference.load();
          if (!png || png.length > 4 * 1024 * 1024) throw new Error();
          if (!form.isConnected) return;
          ink = png;
          preview.src = `data:image/png;base64,${ink}`;
          preview.hidden = !include;
        } catch {
          if (include) status.textContent = say("Could not attach {name}", { name: say("Ink") });
        } finally {
          loading = false;
          refresh();
        }
      });
      form.append(key, preview);
    }
    const open = async (target: ShareTarget) => {
      if (opening || (include ? !ink : !words.value.trim())) return;
      opening = true;
      refresh();
      const message = words.value.trim();
      const text = sketch
        ? [say("Make a sketch for Notes and show it on the canvas."), message]
            .filter(Boolean)
            .join("\n\n")
        : message || say("Read my handwritten note.");
      const ok = await draft(target, {
        title,
        text,
        plainText: text,
        immediate: false,
        ...(include && { ink }),
      });
      if (!form.isConnected) return;
      if (ok) this.root.hidePopover();
      else {
        status.textContent = say("Could not open the chat with {name}.", { name: target.name });
        opening = false;
        refresh();
        status.scrollIntoView({ block: "nearest" });
      }
    };
    this.updateChats = () => {
      chats.replaceChildren(
        targetSection(sketch ? say("Sketch with") : say("Share with"), this.hooks.targets(), open, {
          draftOnly: true,
          newSession: this.hooks.newSession,
        }),
      );
      refresh();
    };
    this.updateChats();
    form.append(status, chats);
    this.root.replaceChildren(heading, form);
    if (matchMedia("(pointer: fine)").matches) words.focus({ preventScroll: true });
  }

  private fetch(item?: Artwork, replace = false): void {
    if (this.selected) return;
    this.selected = item ? { item, replace } : undefined;
    this.root.setAttribute("aria-busy", "true");
    this.waiting = setTimeout(() => {
      this.root.hidePopover();
      if (item) this.hooks.place(this.surface, item, null);
    }, 8000);
    this.hooks.request(++this.request, item?.id);
  }

  take(message: Extract<ToView, { type: "gallery" | "artwork" }>): void {
    if (message.request !== this.request || !this.root.matches(":popover-open")) return;
    clearTimeout(this.waiting);
    this.root.removeAttribute("aria-busy");
    if (message.type === "artwork") {
      const { selected } = this;
      this.root.hidePopover();
      if (selected) {
        const insert = isSketch(selected.item.name) && !selected.replace;
        this.hooks.place(insert ? undefined : this.surface, selected.item, message.data);
      }
      return;
    }
    const list = make("div", "target-list");
    if (!message.items.length) {
      list.append(
        make("p", "pop-empty", say("Sketches and pictures from your chats appear here.")),
      );
    }
    for (const item of message.items) {
      const sketch = isSketch(item.name);
      const row = button("target-main");
      const badge = make("span", "target-badge");
      badge.append(icon(sketch ? "pen" : "file"));
      const info = make("span", "target-info");
      info.append(
        make("span", "target-name", item.name.replace(/\.ink\.svg$/i, "")),
        make("span", "target-sub", `${item.source} · ${say("Insert")}`),
      );
      row.append(badge, info);
      row.addEventListener("click", () => this.fetch(item));
      if (sketch && this.replace) {
        const pair = make("div", "target-row");
        pair.setAttribute("role", "group");
        pair.setAttribute("aria-label", item.name);
        const replace = button("sketch-replace", say("Replace sketch"));
        replace.addEventListener("click", () => this.fetch(item, true));
        pair.append(row, replace);
        list.append(pair);
      } else list.append(row);
    }
    const surface = this.surface;
    if (this.replace && surface) {
      const remove = button("target-main danger", say("Remove sketch"));
      remove.addEventListener("click", () => {
        this.root.hidePopover();
        this.hooks.remove(surface);
      });
      list.append(remove);
    }
    if (this.canvasSlot) this.canvasSlot.replaceChildren(list);
    else this.root.append(list);
  }
}
