import { colorOf, element } from "@documents/client";
import type { Peer } from "@documents/contract";
import { sendableSteps } from "prosemirror-collab";
import type { Node as ProseNode } from "prosemirror-model";
import { Plugin, PluginKey } from "prosemirror-state";
import { Mapping } from "prosemirror-transform";
import { Decoration, DecorationSet, type EditorView } from "prosemirror-view";

interface Place {
  from: number;
  to: number;
}

function placeOf(body: unknown): Place | null {
  const place = body as Partial<Place> | null;
  if (typeof place?.from !== "number" || typeof place.to !== "number") return null;
  if (
    !Number.isSafeInteger(place.from) ||
    !Number.isSafeInteger(place.to) ||
    place.from < 0 ||
    place.to < place.from
  )
    return null;
  return { from: place.from, to: place.to };
}

function shownPlace(mapping: Mapping, place: Place, size: number): Place {
  const from = Math.max(0, Math.min(mapping.map(place.from, 1), size));
  return { from, to: Math.min(Math.max(from, mapping.map(place.to, 1)), size) };
}

interface Shown extends Place {
  peer: Peer;
  color: string;
}

interface Peers {
  shown: readonly Shown[];
  marks: DecorationSet;
}

const peerKey = new PluginKey<Peers>("peers");

function caretFor(name: string, color: string): HTMLElement {
  const label = element("span", "", name);
  label.style.background = color;
  const caret = element("span", "peer-caret", label);
  caret.style.color = color;
  caret.ariaHidden = "true";
  return caret;
}

function peerMarks(doc: ProseNode, shown: readonly Shown[]): DecorationSet {
  const decorations: Decoration[] = [];
  for (const { peer, from, to, color } of shown) {
    if (to > from) {
      decorations.push(Decoration.inline(from, to, { style: `background:${color}33` }));
    }
    decorations.push(
      Decoration.widget(to, () => caretFor(peer.name, color), {
        side: 1,
        key: JSON.stringify([peer.id, peer.name, color]),
      }),
    );
  }
  return DecorationSet.create(doc, decorations);
}

export function peersPlugin(): Plugin<Peers> {
  return new Plugin<Peers>({
    key: peerKey,
    state: {
      init: () => ({ shown: [], marks: DecorationSet.empty }),
      apply(transaction, current, _old, state) {
        const peers = transaction.getMeta(peerKey) as readonly Peer[] | undefined;
        if (!peers && (!transaction.docChanged || current.shown.length === 0)) return current;
        const moved = transaction.docChanged
          ? current.shown.map((place) => ({
              ...place,
              from: transaction.mapping.map(place.from, 1),
              to: transaction.mapping.map(place.to, 1),
            }))
          : current.shown;
        const knownPlaces = peers ? new Map(moved.map((place) => [place.peer, place])) : undefined;
        let pending: Mapping | undefined;
        const shown = peers
          ? peers.flatMap((peer) => {
              const known = knownPlaces?.get(peer);
              if (known) return [known];
              const place = placeOf(peer.place);
              if (!place) return [];
              pending ??= new Mapping(sendableSteps(state)?.steps.map((step) => step.getMap()));
              return [
                {
                  peer,
                  color: colorOf(peer.person),
                  ...shownPlace(pending, place, state.doc.content.size),
                },
              ];
            })
          : moved;
        return { shown, marks: peerMarks(state.doc, shown) };
      },
    },
    props: {
      decorations(state) {
        return peerKey.getState(state)?.marks;
      },
    },
  });
}

export function showPeers(view: EditorView, peers: readonly Peer[]): void {
  view.dispatch(view.state.tr.setMeta(peerKey, peers));
}
