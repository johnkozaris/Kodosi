import { type Attrs, type MarkSpec, type NodeSpec, Schema } from "prosemirror-model";

type Parts = readonly { name: string }[];

/** The schema with which the host reads a file, with how a page shows each part and takes it in. */
export function schemaOf<Node extends string, Mark extends string = never>(
  file: { nodes: Parts; marks: Parts },
  nodes: Readonly<Record<Node, NodeSpec>>,
  marks?: Readonly<Record<Mark, MarkSpec>>,
): Schema<Node | "doc" | "text", Mark> {
  const shown = <Spec>(parts: Parts, page: Readonly<Record<string, Spec>> = {}) =>
    Object.fromEntries(parts.map(({ name, ...rules }) => [name, { ...rules, ...page[name] }]));
  return new Schema({
    nodes: shown(file.nodes, nodes) as Record<Node | "doc" | "text", NodeSpec>,
    marks: shown(file.marks, marks) as Record<Mark, MarkSpec>,
  });
}

/** A mark that is one element without anything else to say. */
export function tagged(tag: string, ...others: string[]): MarkSpec {
  return { parseDOM: [tag, ...others].map((tag) => ({ tag })), toDOM: () => [tag, 0] };
}

/** Attributes that stay in the elements of a page, so that copied text brings them along. */
export type Kept = Readonly<
  Record<
    string,
    {
      data: string;
      /** Pasted text can say anything, but only such a value may stand in a file. */
      fits(value: string): boolean;
      css?(value: string): string | undefined;
    }
  >
>;

export function shown(attrs: Attrs, kept: Kept): Record<string, string> {
  const element: Record<string, string> = {};
  const look: string[] = [];
  for (const [name, { data, css }] of Object.entries(kept)) {
    const value = attrs[name];
    if (!value) continue;
    element[data] = String(value);
    const rule = css?.(String(value));
    if (rule) look.push(rule);
  }
  return look.length > 0 ? { ...element, style: look.join(";") } : element;
}

export function pasted(element: HTMLElement, kept: Kept): Attrs {
  return Object.fromEntries(
    Object.entries(kept).map(([name, { data, fits }]) => {
      const value = element.getAttribute(data);
      return [name, value !== null && fits(value) ? value : null];
    }),
  );
}
