import { button, colorOf, element } from "@documents/client";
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
  readonly element = element("div", "slides-list");
  private readonly buttons = new Map<string, HTMLButtonElement>();
  private readonly open: (slide: string) => void;
  private readonly move: (slide: string, index: number) => void;

  constructor(open: (slide: string) => void, move: (slide: string, index: number) => void) {
    this.open = open;
    this.move = move;
  }

  draw(slides: readonly Slide[], current: string, people: readonly Peer[], canEdit: boolean): void {
    this.buttons.clear();
    for (const [index, { id }] of slides.entries()) {
      const item = button("slides-item", String(index + 1));
      item.addEventListener("click", () => this.open(id));
      if (canEdit) this.letMove(item, id, index);
      this.buttons.set(id, item);
    }
    this.element.replaceChildren(...this.buttons.values());
    this.choose(current);
    this.showPeople(people);
  }

  private letMove(item: HTMLButtonElement, id: string, index: number): void {
    item.draggable = true;
    item.addEventListener("dragstart", ({ dataTransfer }) => dataTransfer?.setData(DRAGGED, id));
    item.addEventListener("dragover", (event) => event.preventDefault());
    item.addEventListener("drop", (event) => {
      event.preventDefault();
      const moved = event.dataTransfer?.getData(DRAGGED);
      if (moved && moved !== id && this.buttons.has(moved)) this.move(moved, index);
    });
  }

  choose(current: string): void {
    for (const [id, item] of this.buttons) item.ariaPressed = String(id === current);
  }

  showPeople(people: readonly Peer[]): void {
    for (const group of this.element.querySelectorAll(".slides-peers")) group.remove();
    for (const { name, person, place } of people) {
      const item = this.buttons.get((place as Place | null)?.slide ?? "");
      if (!item) continue;
      const group =
        item.querySelector(".slides-peers") ?? item.appendChild(element("span", "slides-peers"));
      const dot = group.appendChild(element("span", "slides-peer"));
      dot.title = name;
      dot.style.background = colorOf(person);
    }
  }
}
