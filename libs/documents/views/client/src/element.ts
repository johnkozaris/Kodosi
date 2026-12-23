/** A new element of this class that holds these parts. */
export function element<Tag extends keyof HTMLElementTagNameMap>(
  tag: Tag,
  className: string,
  ...parts: (Node | string)[]
): HTMLElementTagNameMap[Tag] {
  const made = document.createElement(tag);
  made.className = className;
  made.append(...parts);
  return made;
}

export function button(className: string, ...parts: (Node | string)[]): HTMLButtonElement {
  const made = element("button", className, ...parts);
  made.type = "button";
  return made;
}
