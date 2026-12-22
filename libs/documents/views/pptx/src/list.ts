import { colorOf } from "@documents/client";
import type { Peer } from "@documents/contract";
import type { Slide } from "./deck";

/** Where someone is in a deck. */
export interface Place {
  slide?: string;
  shape?: string;
}

const DRAGGED = "application/x-kodosi-slide";

/** The slides by their numbers, with the people who are on them. */
export class SlideList {
  readonly element = document.createElement("div");
  private readonly buttons = new Map<string, HTMLButtonElement>();
  private readonly open: (slide: string) => void;
  private readonly move: (slide: string, index: number) => void;

  constructor(open: (slide: string) => void, move: (slide: string, index: number) => void) {
    this.element.className = "slides-list";
    this.open = open;
    this.move = move;
  }

  draw(slides: readonly Slide[], current: string, people: readonly Peer[], canEdit: boolean): void {
    this.buttons.clear();
    for (const [index, { id }] of slides.entries()) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "slides-item";
      button.textContent = String(index + 1);
      button.addEventListener("click", () => this.open(id));
      if (canEdit) this.letMove(button, id, index);
      this.buttons.set(id, button);
    }
    this.element.replaceChildren(...this.buttons.values());
    this.choose(current);
    this.showPeople(people);
  }

  private letMove(button: HTMLButtonElement, id: string, index: number): void {
    button.draggable = true;
    button.addEventListener("dragstart", ({ dataTransfer }) => dataTransfer?.setData(DRAGGED, id));
    button.addEventListener("dragover", (event) => event.preventDefault());
    button.addEventListener("drop", (event) => {
      event.preventDefault();
      const moved = event.dataTransfer?.getData(DRAGGED);
      if (moved && moved !== id && this.buttons.has(moved)) this.move(moved, index);
    });
  }

  choose(current: string): void {
    for (const [id, button] of this.buttons) button.ariaPressed = String(id === current);
  }

  showPeople(people: readonly Peer[]): void {
    for (const group of this.element.querySelectorAll(".slides-peers")) group.remove();
    for (const { name, person, place } of people) {
      const button = this.buttons.get((place as Place | null)?.slide ?? "");
      if (!button) continue;
      const group =
        button.querySelector(".slides-peers") ?? button.appendChild(document.createElement("span"));
      group.className = "slides-peers";
      const dot = group.appendChild(document.createElement("span"));
      dot.className = "slides-peer";
      dot.title = name;
      dot.style.background = colorOf(person);
    }
  }
}
