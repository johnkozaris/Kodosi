import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import type { FromSheet, Mark, Place, Shows, Stroke, ToSheet } from "@notes/contract";
import { type Picture, type Pictures, Shared } from "./shared";

type Step = [who: "Ana" | "Ben", how: string, ...what: never[]];

/** The computer of the session plays the same conversation in its own test, so both sides keep the same rules. */
const conversation = await Bun.file(new URL("two-devices.jsonl", import.meta.url)).text();
const steps = conversation
  .trim()
  .split("\n")
  .map((line) => JSON.parse(line) as string | Step);

class Album implements Pictures {
  place: Place;
  private readonly pictures: Picture[] = [];

  constructor(place: Place, first: Picture) {
    this.place = place;
    this.pictures.push(first);
  }

  get count(): number {
    return this.pictures.length;
  }

  get names(): string[] {
    return this.pictures.map(({ data }) => data);
  }

  at(index: number): Picture {
    return this.pictures[index]!;
  }

  begin(place: Place): void {
    this.place = place;
    this.pictures.length = 0;
  }

  lay({ mime, data, top, over }: Picture): void {
    this.pictures.push({ mime, data, top, over });
  }
}

const picture = (data: string, top: number): Picture => ({
  mime: "image/png",
  data,
  top,
  over: [],
});
const stroke = (id: number): Stroke => ({ id, width: 4, points: [] });

function device(name: string, width: number, whole: number, shows: Shows = { revision: 3 }) {
  const said: ToSheet[] = [];
  const wanted: number[] = [];
  let [line, over] = [false, false];
  const place = { shows, width, height: 600, whole };
  const album = new Album(place, picture(`${name}0`, 0));
  const shared = new Shared(album, {
    // Without a line it goes nowhere.
    say: (message) => line && said.push(message),
    changed: () => {},
    drawn: () => {},
    wanted: (line) => wanted.push(line),
    over: () => {
      over = true;
    },
  });
  return {
    said,
    opens: () => {
      line = true;
      shared.attach();
    },
    leaves: () => {
      line = false;
    },
    draws: (...ids: number[]) => shared.change(ids.map(stroke), []),
    drops: (...ids: number[]) => shared.change([], ids),
    scrolls: () => shared.lay(picture(`${name}1`, 600)),
    wants: (line: number) => shared.want(line),
    "is asked for": (line: number) => expect(wanted.shift()).toBe(line),
    says: (message: ToSheet) => expect(said.shift()).toEqual(message),
    hears: (message: FromSheet) => shared.take(message),
    sees: (...ids: number[]) => expect(shared.marks.map(({ id }) => id)).toEqual(ids),
    has: (...names: string[]) => expect(album.names).toEqual(names),
    stays: () => expect(over).toBe(false),
    "is done": () => expect(over).toBe(true),
  };
}

let ids: ReturnType<typeof spyOn>;

beforeEach(() => {
  let sheets = 0;
  ids = spyOn(crypto, "randomUUID").mockImplementation(
    () => `sheet-${++sheets}` as ReturnType<typeof crypto.randomUUID>,
  );
});

afterEach(() => ids.mockRestore());

test("two devices show the same marks, through lost connections and what others take off", () => {
  const devices = { Ana: device("Ana", 900, 1200), Ben: device("Ben", 400, 2100) };
  for (const step of steps) {
    if (typeof step === "string") continue;
    const [who, how, ...what] = step;
    const does: Record<string, unknown> = devices[who];
    (does[how] as (...what: never[]) => void)(...what);
  }
  expect([...devices.Ana.said, ...devices.Ben.said]).toEqual([]);
});

test("ink that waits for a line goes on no other picture of a browser", () => {
  const shows = { address: "https://example.com" };
  const ana = device("Ana", 900, 600, shows);
  ana.opens();
  ana.hears({ type: "sheet", sheet: null });
  ana.draws(1);
  ana.leaves();
  ana.draws(2);
  ana.opens();
  // Ben took all of it off meanwhile, and began again with the page somewhere else.
  const place = { shows, width: 900, height: 600, whole: 600 };
  const marks: Mark[] = [{ ...stroke(9), by: "Ben" }];
  ana.hears({ type: "sheet", sheet: { id: "sheet-of-ben", place, stills: 1, marks } });
  ana.sees(9);
  expect(ana.said.filter(({ type }) => type === "change")).toEqual([]);
});
