import type { Sent } from "@documents/client";
import { followsLinks, LiveText, textKeys } from "@documents/text";
import { type Attrs, Node as ProseNode } from "prosemirror-model";
import { type Command, type Plugin, TextSelection } from "prosemirror-state";
import type { Change, Deck } from "./deck";
import { schema } from "./text";

// What someone types over all words keeps the place and look of the first paragraph.
const selectWords: Command = ({ doc, tr }, dispatch) => {
  const words = TextSelection.between(doc.resolve(0), doc.resolve(doc.content.size));
  dispatch?.(tr.setSelection(words));
  return true;
};

function docOf(text: unknown): ProseNode {
  return ProseNode.fromJSON(schema, text);
}

interface Known {
  slide: string;
  shape: string;
  text: LiveText;
}

/** The texts of the shapes. Each is one that people write together. */
export class Texts {
  private readonly client = crypto.randomUUID();
  private readonly plugins: readonly Plugin[];
  private known = new Map<string, Known>();

  constructor(follow: (link: Attrs) => void) {
    this.plugins = [...textKeys({ "Mod-a": selectWords }), followsLinks(follow)];
  }

  of(slide: string, shape: string): LiveText | undefined {
    return this.known.get(`${slide}/${shape}`)?.text;
  }

  /** Keeps one text for each shape that has words. */
  follow(deck: Deck): void {
    const before = this.known;
    this.known = new Map();
    for (const slide of deck.slides) {
      for (const { id, text } of slide.shapes) {
        if (!text) continue;
        const key = `${slide.id}/${id}`;
        const made = () => new LiveText(docOf(text), this.plugins, this.client);
        this.known.set(key, before.get(key) ?? { slide: slide.id, shape: id, text: made() });
      }
    }
  }

  /** Goes on in a newly opened file. Returns the words that no longer fit. */
  reopen(deck: Deck, sent: Sent): string {
    const before = this.known;
    this.follow(deck);
    const lost = [...before.values()].map(({ slide, shape, text }) => {
      const now = deck.shape(slide, shape)?.text;
      return now ? text.reopen(docOf(now), this.plugins, sent) : text.left(sent);
    });
    return lost.filter(Boolean).join("\n\n");
  }

  /** What was typed and has to go to the host. */
  waiting(): Change[] {
    return [...this.known.values()].flatMap(({ slide, shape, text }) => {
      const steps = text.batch();
      return steps ? [{ kind: "text", slide, shape, steps }] : [];
    });
  }
}
