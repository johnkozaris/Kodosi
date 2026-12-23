import { schemaOf } from "@documents/text";
import file from "../../../crates/plain/schema.json";

export const schema = schemaOf(file, {
  line: {
    parseDOM: [{ tag: "div" }, { tag: "p" }],
    toDOM: () => ["div", { class: "plain-line" }, 0],
  },
});
