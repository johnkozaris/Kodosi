import { say } from "@notes/words";
import { dateOf, format, later, mondayOf } from "../dates";
import { button, hint, iconButton, label, make } from "../dom";

interface Hooks {
  picked(day: string): void;
}

interface Mark {
  readonly key: HTMLButtonElement;
  readonly weekday: HTMLSpanElement;
  readonly date: HTMLSpanElement;
}

/** The days around the one in front, at the foot of its page. */
export class Week {
  readonly root = make("nav", "week float");
  private readonly before = iconButton("sign step", "before", say("The week before"));
  private readonly after = iconButton("sign step", "after", say("The week after"));
  private readonly marks: readonly Mark[] = Array.from({ length: 7 }, () => {
    const mark = {
      key: button("day"),
      weekday: make("span", "weekday"),
      date: make("span", "date"),
    };
    mark.key.append(mark.weekday, mark.date);
    return mark;
  });
  private monday = "";
  /** How far the arrows go, in days. */
  private step = 7;

  constructor(hooks: Hooks) {
    this.root.append(this.before, ...this.marks.map((mark) => mark.key), this.after);
    for (const key of this.root.querySelectorAll("button"))
      key.addEventListener("click", () => hooks.picked(key.dataset.day!));
  }

  /** Where the row has no room, the arrows stand beside the date and go one day at a time. */
  placeArrows(heading?: HTMLElement): void {
    if (this.before.parentElement === (heading ?? this.root)) return;
    if (heading) heading.append(this.before, this.after);
    else {
      this.root.prepend(this.before);
      this.root.append(this.after);
    }
    this.step = heading ? 1 : 7;
    label(this.before, heading ? say("The day before") : say("The week before"));
    label(this.after, heading ? say("The day after") : say("The week after"));
  }

  draw(picked: string, today: string, about: (day: string) => string | undefined): void {
    this.before.dataset.day = later(picked, -this.step);
    this.after.dataset.day = later(picked, this.step);
    if (this.root.hidden) return;
    const monday = mondayOf(picked);
    const turned = monday !== this.monday;
    this.monday = monday;
    this.marks.forEach(({ key, weekday, date }, at) => {
      const day = later(monday, at);
      if (turned) {
        const shown = dateOf(day);
        key.dataset.day = day;
        weekday.textContent = format(shown, { weekday: "short" });
        date.textContent = String(shown.getDate());
        key.setAttribute("aria-label", format(shown, { dateStyle: "full" }));
      }
      const line = about(day);
      key.classList.toggle("today", day === today);
      key.classList.toggle("written", line !== undefined);
      if (day === picked) key.setAttribute("aria-current", "date");
      else key.removeAttribute("aria-current");
      hint(key, day !== picked ? line : undefined);
    });
  }
}
