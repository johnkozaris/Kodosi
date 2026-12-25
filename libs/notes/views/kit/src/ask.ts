import { say } from "@notes/words";
import { base64ToBytes } from "./attachments";
import { button, icon, iconButton, make } from "./dom";
import { sheet, WIDE } from "./ink";
import { readSketch, type Sketch } from "./pencil";

export interface AskRequest {
  readonly requestId: string;
  readonly targetId: string;
  readonly text: string;
  readonly sketch?: boolean | undefined;
  readonly ink?: string | undefined;
}

export interface AskArtwork {
  readonly name: string;
  readonly mime: string;
  readonly data: string;
}

export interface AskUpdate {
  readonly requestId: string;
  readonly status: "working" | "done" | "error";
  readonly text?: string | undefined;
  readonly artwork?: AskArtwork | undefined;
  readonly error?: string | undefined;
}

export interface AskJob {
  readonly requestId: string;
  readonly leaf: string;
  readonly targetId: string;
  readonly targetName: string;
  readonly text: string;
  readonly sketch: boolean;
  readonly ink?: string | undefined;
  readonly surface?: string | undefined;
  status: "working" | "done" | "error";
  replyText?: string | undefined;
  artwork?: AskArtwork | undefined;
  parsedSketch?: Sketch | undefined;
  error?: string | undefined;
  dismissed: boolean;
}

interface Hooks {
  append(job: AskJob): Promise<boolean> | boolean;
  replace(job: AskJob): boolean;
  canReplace(surface: string): boolean;
  retry(job: AskJob): void;
  cancel(requestId: string): void;
  openTarget?: ((targetId: string) => void) | undefined;
  notify(message: string): void;
  changed(): void;
}

function isInkSvg(name: string): boolean {
  return /\.ink\.svg$/i.test(name);
}

function decodeSketch(artwork: AskArtwork | undefined): Sketch | undefined {
  if (!artwork || !isInkSvg(artwork.name) || !artwork.data) return undefined;
  try {
    const source = new TextDecoder().decode(base64ToBytes(artwork.data));
    return readSketch(source);
  } catch {
    return undefined;
  }
}

export class AskStore {
  private readonly jobs = new Map<string, AskJob>();

  start(job: Omit<AskJob, "status" | "dismissed">): AskJob {
    // Dismiss any previous completed/errored card on this same leaf so the new Ask is front and center.
    for (const existing of this.jobs.values()) {
      if (existing.leaf === job.leaf && existing.status !== "working") {
        existing.dismissed = true;
      }
    }
    const created: AskJob = { ...job, status: "working", dismissed: false };
    this.jobs.set(created.requestId, created);
    // Keep memory bounded while retaining active work across notes.
    if (this.jobs.size > 32) {
      const oldest = [...this.jobs.values()].find((entry) => entry.dismissed);
      if (oldest) this.jobs.delete(oldest.requestId);
    }
    return created;
  }

  update(update: AskUpdate): AskJob | undefined {
    const job = this.jobs.get(update.requestId);
    if (!job || job.dismissed) return undefined;
    job.status = update.status;
    if (update.text !== undefined) job.replyText = update.text;
    if (update.error !== undefined) job.error = update.error;
    if (update.artwork !== undefined) {
      job.artwork = update.artwork;
      job.parsedSketch = decodeSketch(update.artwork);
    }
    return job;
  }

  currentFor(leaf: string): AskJob | undefined {
    let found: AskJob | undefined;
    for (const job of this.jobs.values()) {
      if (!job.dismissed && job.leaf === leaf) found = job;
    }
    return found;
  }

  canApply(requestId: string, activeLeaf: string): AskJob | undefined {
    const job = this.jobs.get(requestId);
    if (!job || job.dismissed || job.leaf !== activeLeaf || job.status !== "done") return undefined;
    return job;
  }

  dismiss(requestId: string): void {
    const job = this.jobs.get(requestId);
    if (job) job.dismissed = true;
  }

  has(requestId: string): boolean {
    return this.jobs.has(requestId);
  }
}

export class AskBar {
  readonly root = make("section", "ask-bar");
  private readonly hooks: Hooks;
  private readonly store = new AskStore();
  private activeLeaf = "";
  private appending = false;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.hidden = true;
    this.root.setAttribute("aria-live", "polite");
    this.root.setAttribute("aria-label", say("AI agents"));
  }

  start(job: Omit<AskJob, "status" | "dismissed">): AskJob {
    const created = this.store.start(job);
    if (created.leaf === this.activeLeaf) this.draw();
    return created;
  }

  update(update: AskUpdate): void {
    const job = this.store.update(update);
    if (!job) return;
    if (job.leaf === this.activeLeaf) {
      this.draw();
    } else if (update.status === "done") {
      this.hooks.notify(say("Reply ready from {name}", { name: job.targetName }));
    }
  }

  showLeaf(leaf: string): void {
    if (leaf === this.activeLeaf) return;
    this.activeLeaf = leaf;
    this.draw();
  }

  hasJob(requestId: string): boolean {
    return this.store.has(requestId);
  }

  currentJob(): AskJob | undefined {
    return this.store.currentFor(this.activeLeaf);
  }

  private dismiss(job: AskJob): void {
    this.store.dismiss(job.requestId);
    this.draw();
  }

  private draw(): void {
    const job = this.currentJob();
    if (!job) {
      const wasVisible = !this.root.hidden;
      this.root.hidden = true;
      this.root.replaceChildren();
      if (wasVisible) this.hooks.changed();
      return;
    }

    this.root.hidden = false;
    this.root.dataset.state = job.status;
    const head = make("div", "ask-head");
    const badge = make("span", "ask-title");
    badge.append(icon("agent"), make("span", "ask-name", job.targetName));
    if (job.status === "working") {
      badge.append(make("span", "ask-status", `· ${say("Working…")}`));
    }
    head.append(badge);

    const actions = make("div", "ask-actions");
    if (job.status === "working") {
      if (this.hooks.openTarget) {
        const open = button("ask-btn ghost", say("Open chat"));
        open.addEventListener("click", () => this.hooks.openTarget?.(job.targetId));
        actions.append(open);
      }
      const cancel = button("ask-btn ghost", say("Cancel"));
      cancel.addEventListener("click", () => {
        this.hooks.cancel(job.requestId);
        this.dismiss(job);
      });
      actions.append(cancel);
      head.append(actions);
      this.root.replaceChildren(head);
      this.hooks.changed();
      return;
    }

    if (job.status === "error") {
      const retry = button("ask-btn primary", say("Retry"));
      retry.addEventListener("click", () => {
        this.dismiss(job);
        this.hooks.retry(job);
      });
      actions.append(retry);
      if (this.hooks.openTarget) {
        const open = button("ask-btn ghost", say("Open chat"));
        open.addEventListener("click", () => this.hooks.openTarget?.(job.targetId));
        actions.append(open);
      }
      const close = iconButton("tool ask-close", "close", say("Dismiss"));
      close.addEventListener("click", () => this.dismiss(job));
      actions.append(close);
      head.append(actions);
      const msg = make(
        "p",
        "ask-error",
        job.error?.trim() || say("Could not get a reply from {name}.", { name: job.targetName }),
      );
      this.root.replaceChildren(head, msg);
      this.hooks.changed();
      return;
    }

    const canAppend = !!(job.replyText?.trim() || job.parsedSketch || job.artwork);
    if (canAppend) {
      const append = button("ask-btn primary", say("Append below"));
      append.disabled = this.appending;
      append.addEventListener("click", async () => {
        if (this.appending) return;
        this.appending = true;
        append.disabled = true;
        try {
          const ok = await this.hooks.append(job);
          if (ok) this.dismiss(job);
        } finally {
          this.appending = false;
          if (append.isConnected) append.disabled = false;
        }
      });
      actions.append(append);
    }
    if (job.surface && job.parsedSketch && this.hooks.canReplace(job.surface)) {
      const replace = button("ask-btn", say("Replace sketch"));
      replace.addEventListener("click", () => {
        if (this.hooks.replace(job)) this.dismiss(job);
      });
      actions.append(replace);
    }
    const retry = button("ask-btn ghost", say("Retry"));
    retry.addEventListener("click", () => {
      this.dismiss(job);
      this.hooks.retry(job);
    });
    actions.append(retry);
    if (this.hooks.openTarget) {
      const open = button("ask-btn ghost", say("Open chat"));
      open.addEventListener("click", () => this.hooks.openTarget?.(job.targetId));
      actions.append(open);
    }
    const close = iconButton("tool ask-close", "close", say("Dismiss"));
    close.addEventListener("click", () => this.dismiss(job));
    actions.append(close);
    head.append(actions);

    const body = make("div", "ask-body");
    if (job.replyText?.trim()) {
      body.append(make("div", "ask-preview", job.replyText.trim()));
    }
    if (job.parsedSketch) {
      const wrap = make("div", "ask-sketch");
      wrap.append(
        sheet({
          height: job.parsedSketch.height || WIDE,
          strokes: [],
          sketch: job.parsedSketch.paths,
        }),
      );
      body.append(wrap);
    } else if (
      job.artwork?.data &&
      job.artwork.mime.startsWith("image/") &&
      !isInkSvg(job.artwork.name)
    ) {
      const img = document.createElement("img");
      img.className = "ask-image";
      img.alt = job.artwork.name;
      img.src = `data:${job.artwork.mime};base64,${job.artwork.data}`;
      body.append(img);
    }

    this.root.replaceChildren(head, ...(body.childElementCount ? [body] : []));
    this.hooks.changed();
  }
}
