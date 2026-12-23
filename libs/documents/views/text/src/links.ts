import { opensLink } from "@documents/client";
import type { Attrs } from "prosemirror-model";
import { Plugin } from "prosemirror-state";

/** Follows the links of a text for whoever reads it, or holds the command key. */
export function followsLinks(follow: (link: Attrs) => void): Plugin {
  return new Plugin({
    props: {
      handleClick(view, _position, event) {
        if (!opensLink(event, view.editable) || !(event.target instanceof Element)) return false;
        const link = event.target.closest("a[data-link]");
        if (!link || !view.dom.contains(link)) return false;
        const words = view.state.doc.nodeAt(view.posAtDOM(link, 0, 1));
        const mark = words?.marks.find(({ type }) => type.name === "link");
        if (mark) follow(mark.attrs);
        return mark !== undefined;
      },
    },
  });
}
