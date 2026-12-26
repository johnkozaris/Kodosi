import { button, hint, make } from "../dom";

interface InlineHooks {
  onLink(url: string): void;
}

const TOKEN =
  /(\*\*[^*\n]+?\*\*|~~[^~\n]+?~~|`[^`\n]+`|\*[^*\n]+?\*|\[[^\]]+\]\(https?:\/\/[^\s)]+\)|https?:\/\/[^\s<>()]+)/g;

const MARKS = [
  ["**", "strong", ""],
  ["~~", "del", ""],
  ["`", "code", "md-code"],
  ["*", "em", ""],
] as const;

export function appendHighlighted(parent: Node, text: string, query: string): void {
  if (!query) {
    parent.appendChild(document.createTextNode(text));
    return;
  }
  const lower = text.toLowerCase();
  const needle = query.toLowerCase();
  let at = 0;
  while (at < text.length) {
    const found = lower.indexOf(needle, at);
    if (found < 0) {
      parent.appendChild(document.createTextNode(text.slice(at)));
      break;
    }
    if (found > at) parent.appendChild(document.createTextNode(text.slice(at, found)));
    const mark = document.createElement("mark");
    mark.className = "match";
    mark.textContent = text.slice(found, found + needle.length);
    parent.appendChild(mark);
    at = found + needle.length;
  }
}

export function renderInline(text: string, hooks: InlineHooks, query: string): DocumentFragment {
  const frag = document.createDocumentFragment();
  if (!text) {
    frag.appendChild(document.createElement("br"));
    return frag;
  }
  let last = 0;
  TOKEN.lastIndex = 0;
  for (const match of text.matchAll(TOKEN)) {
    const start = match.index ?? 0;
    const raw = match[0];
    if (start > last) appendHighlighted(frag, text.slice(last, start), query);
    const marked = MARKS.find(([mark]) => raw.startsWith(mark));
    if (marked) {
      const [mark, tag, className] = marked;
      const run = make(tag, className);
      appendHighlighted(run, raw.slice(mark.length, -mark.length), query);
      frag.appendChild(run);
    } else {
      const splitAt = raw.startsWith("[") ? raw.indexOf("](") : -1;
      const label = splitAt < 0 ? raw : raw.slice(1, splitAt);
      const url = splitAt < 0 ? raw : raw.slice(splitAt + 2, -1);
      const link = button("md-link");
      appendHighlighted(link, label, query);
      hint(link, url);
      link.addEventListener("mousedown", (e) => e.preventDefault());
      link.addEventListener("click", (e) => {
        e.stopPropagation();
        hooks.onLink(url);
      });
      frag.appendChild(link);
    }
    last = start + raw.length;
  }
  if (last < text.length) appendHighlighted(frag, text.slice(last), query);
  return frag;
}
