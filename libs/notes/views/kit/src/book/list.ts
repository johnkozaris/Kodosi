import type { PageEntry } from "@notes/contract";

/** The notes and their categories, in the person's order. */
export interface List {
  readonly pages: PageEntry[];
  readonly categories: string[];
}

/** A note that nobody wrote on yet. */
export function blankPage(what: Partial<PageEntry>): PageEntry {
  const now = Date.now();
  return {
    id: crypto.randomUUID(),
    name: "",
    kind: "notes",
    createdAt: now,
    updatedAt: now,
    pinned: false,
    category: "",
    ...what,
  };
}

/** When a note was written on last. */
export function changedAt({ createdAt, updatedAt }: PageEntry): number {
  return updatedAt || createdAt;
}

/** A list with every category that a note in it has. */
export function whole({ pages, categories }: List): List {
  const named = pages.flatMap(({ category }) => category || []);
  return { pages, categories: [...new Set([...categories, ...named])] };
}

/** The times of a note that somebody writes on now. */
export function touched({ createdAt }: PageEntry): Pick<PageEntry, "createdAt" | "updatedAt"> {
  const updatedAt = Date.now();
  return { createdAt: createdAt || updatedAt, updatedAt };
}

function samePage(page: PageEntry, other: PageEntry | undefined): boolean {
  return page === other || (!!other && !Object.keys(changed(other, page)).length);
}

export function sameList(one: List, other: List): boolean {
  return (
    one.pages.length === other.pages.length &&
    one.pages.every((page, at) => samePage(page, other.pages[at])) &&
    one.categories.length === other.categories.length &&
    one.categories.every((name, at) => name === other.categories[at])
  );
}

function changed(from: PageEntry | undefined, to: PageEntry): Partial<PageEntry> {
  const was = new Map(Object.entries(from ?? {}));
  return Object.fromEntries(Object.entries(to).filter(([key, value]) => was.get(key) !== value));
}

function byId(pages: readonly PageEntry[]): ReadonlyMap<string, PageEntry> {
  return new Map(pages.map((page) => [page.id, page]));
}

/**
 * What was done to a list since it was `from`, done to the list of `now`. A note that stays as it is
 * stays the same object, so that nobody has to draw it again.
 */
export function carried(from: List, to: List, now: List): List {
  const [was, mine, there] = [byId(from.pages), byId(to.pages), byId(now.pages)];
  const pages = now.pages
    .filter(({ id }) => mine.has(id) || !was.has(id))
    .map((page) => {
      const own = mine.get(page.id);
      const next = own ? { ...page, ...changed(was.get(page.id), own) } : page;
      return own && samePage(next, own) ? own : next;
    });
  for (const [at, page] of to.pages.entries())
    if (!was.has(page.id) && !there.has(page.id)) pages.splice(at, 0, page);
  const added = to.categories.filter((name) => !from.categories.includes(name));
  const kept = now.categories.filter(
    (name) => to.categories.includes(name) || !from.categories.includes(name),
  );
  return { pages, categories: [...new Set([...kept, ...added])] };
}
