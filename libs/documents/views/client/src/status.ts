import type { ClosedReason, Peer } from "@documents/contract";
import { say } from "@documents/words";
import { button, element } from "./element";

const PEOPLE_COLORS = ["#3c8db5", "#8573d1", "#2f92a3", "#c2659a", "#b58428", "#b362b6", "#607fcc"];
const HASH_START = 0xcbf29ce484222325n;
const HASH_PRIME = 0x100000001b3n;

export function colorOf(person: string): string {
  let hash = HASH_START;
  for (const byte of new TextEncoder().encode(person)) {
    hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * HASH_PRIME);
  }
  return PEOPLE_COLORS[Number(hash % BigInt(PEOPLE_COLORS.length))] ?? "#3c8db5";
}

function initialsOf(name: string): string {
  const letters = name
    .trim()
    .split(/\s+/)
    .filter((word) => word.length > 0)
    .slice(0, 2)
    .map((word) => String.fromCodePoint(word.codePointAt(0) ?? 0))
    .join("")
    .toUpperCase();
  return letters || "·";
}

function isAgent({ id }: Peer): boolean {
  return id.startsWith("agent-");
}

/** Whoever has the document open on two devices is there once. An agent is somebody of its own. */
function whoOf(peer: Peer): string {
  return isAgent(peer) ? peer.id : peer.person;
}

export class Status {
  private readonly state = element("output", "document-state");
  private readonly people = element("div", "document-peers");
  readonly element = element("div", "document-status", this.state, this.people);
  private readonly root: HTMLElement;
  private readonly marks = new Map<string, HTMLElement>();
  private devices = new Map<string, string>();
  private readonly reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
  private readonly notice = element("div", "");
  private readonly told = element("div", "document-told");
  private question: HTMLElement | undefined;

  constructor(root: HTMLElement) {
    this.root = root;
    this.notice.role = "status";
    this.told.role = "status";
  }

  peers(peers: readonly Peer[]): void {
    this.devices = new Map(peers.map((peer) => [peer.id, whoOf(peer)]));
    const present = new Set(this.devices.values());
    for (const [who, mark] of this.marks) {
      if (present.has(who)) continue;
      mark.remove();
      this.marks.delete(who);
    }
    for (const peer of peers) {
      const { name, person } = peer;
      const title = isAgent(peer) ? say("Agent · {name}", { name }) : name;
      const mark = this.marks.get(whoOf(peer)) ?? this.people.appendChild(element("span", ""));
      this.marks.set(whoOf(peer), mark);
      if (mark.title === title) continue;
      mark.className = isAgent(peer) ? "document-peer document-agent" : "document-peer";
      mark.role = "img";
      mark.title = title;
      mark.ariaLabel = title;
      mark.textContent = initialsOf(name);
      mark.style.background = colorOf(person);
    }
  }

  edited(id: string): void {
    const mark = this.marks.get(this.devices.get(id) ?? "");
    if (!mark || this.root.dataset.motion === "reduce" || this.reducedMotion.matches) return;
    if (mark.getAnimations().length) return;
    mark.animate([{ outlineColor: mark.style.backgroundColor }, { outlineColor: "transparent" }], {
      duration: 1200,
      easing: "ease-out",
    });
  }

  /** Whether the file has every change. Someone can have to choose first which version stays in it. */
  saved(waits: boolean, choose?: (mine: boolean) => void): void {
    const text = waits ? say("Waiting to save") : say("Saved");
    if (this.state.value !== text) this.state.value = text;
    if (!choose) this.letGo();
    else {
      this.question ??= this.ask(
        say(
          "Another program changed the same place in this file. The changes made here are not saved yet.",
        ),
        {
          [say("Save them as a copy")]: () => choose(false),
          [say("Put them in the file")]: () => choose(true),
        },
      );
    }
  }

  private letGo(): void {
    this.question?.remove();
    this.question = undefined;
  }

  /** Says where the version is that did not stay in the file. */
  copied(name: string, mine: boolean): void {
    const words = mine
      ? say("What the other program wrote is now in “{name}”, in the same folder.", { name })
      : say("The changes made here are now in “{name}”, in the same folder.", { name });
    this.leave(words);
  }

  joined(recovery: boolean): void {
    if (recovery) {
      this.showNotice(
        "document-recovery",
        say("Edits couldn’t be restored. You’re viewing the last saved version."),
      );
      return;
    }
    this.notice.remove();
    this.letGo();
    this.state.value = "";
  }

  away(): void {
    if (this.notice.classList.contains("document-closed") && this.notice.parentNode) return;
    this.showNotice(
      "document-away",
      say("The computer with this file is offline. Your edits wait here."),
    );
  }

  closed(reason: ClosedReason): void {
    this.showNotice("document-closed", closedText(reason));
  }

  private showNotice(kind: string, text: string): void {
    this.letGo();
    this.state.value = "";
    this.notice.className = kind;
    this.notice.textContent = text;
    this.root.append(this.notice);
  }

  /** Says what someone should know now, until there is nothing to say. */
  tell(text: string): void {
    if (this.told.textContent === text) return;
    this.told.textContent = text;
    if (text) this.root.append(this.told);
    else this.told.remove();
  }

  kept(text: string): void {
    const words = text
      ? say("Some of your edits no longer fit the file. Here is what you wrote:")
      : say("Some of your edits no longer fit the file.");
    this.leave(words, text);
  }

  /** Says something that stays until someone closes it. */
  private leave(words: string, text = ""): void {
    const notice = this.ask(words, { [say("Close")]: () => notice.remove() }, text);
  }

  /** Says something with keys for what someone can do about it, and the words that it is about. */
  ask(words: string, keys: Readonly<Record<string, () => void>>, text = ""): HTMLElement {
    const row = element("div", "document-keys");
    // The keyboard stays where someone writes.
    row.addEventListener("mousedown", (event) => event.preventDefault());
    for (const [label, press] of Object.entries(keys)) {
      const key = button("", label);
      key.addEventListener("click", press);
      row.append(key);
    }
    const about = text ? [element("div", "document-kept-text", text)] : [];
    const notice = element("div", "document-kept", element("p", "", words), ...about, row);
    notice.role = "status";
    this.root.append(notice);
    return notice;
  }
}

function closedText(reason: ClosedReason): string {
  switch (reason) {
    case "removed":
      return say("Someone removed this file.");
    case "clientOutdated":
      return say("Update this app to open this document.");
    case "hostOutdated":
      return say("Update the app on the computer with this file to open this document.");
    default:
      return say("This document closed.");
  }
}
