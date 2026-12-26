import { agents, icons } from "./generated/icons";

const SVG = "http://www.w3.org/2000/svg";

const ICONS = {
  ...icons,
  tag: "M3 3H13L22 12L12 22L3 13ZM5 5V12.17L12 19.17L19.17 12L12.17 5ZM7 7V10H10V7Z",
  numbered: "M3 4H6V10H4V6H3ZM3 13H8V17H5V18H8V20H3V15.5H6V15H3ZM10 6H21V8H10ZM10 15H21V17H10Z",
};

/** The tools over the page are drawn in lines, larger and lighter than the icons of a list. */
const GLYPHS = {
  arrow: "M4 20 20 4H10M20 4V14",
  circle: "M12 3a9 9 0 1 1 0 18a9 9 0 1 1 0-18Z",
  close: "M5 5 19 19M5 19 19 5",
  copy: "M10.5 8H18.5A2.5 2.5 0 0 1 21 10.5V18.5A2.5 2.5 0 0 1 18.5 21H10.5A2.5 2.5 0 0 1 8 18.5V10.5A2.5 2.5 0 0 1 10.5 8ZM4 16Q2 16 2 14V5Q2 2 5 2H14Q16 2 16 5",
  diamond: "M12 2 22 12 12 22 2 12Z",
  down: "M6 9l6 6 6-6",
  eraser: "M4 17a2 2 0 0 1 0-3L14 4a2 2 0 0 1 3 0l4 4a2 2 0 0 1 0 3L11 21H8ZM8 10l7 7M10 21H21",
  expand: "M3 9V3H9M15 3H21V9M21 15V21H15M3 15V21H9",
  fineliner: "M3 21 5 15 17 3a2.85 2.85 0 0 1 4 4L9 19ZM5 15l4 4M15 5l4 4M3 21l2.5-1",
  fold: "M5 6l7 7 7-7M5 19H19",
  format: "M2.5 18 7.5 6l5 12M4.2 14H10.8M21 12v6M21 15a2.9 2.9 0 1 1-5.8 0a2.9 2.9 0 1 1 5.8 0",
  grip: "M6 9h.01M12 9h.01M18 9h.01M6 15h.01M12 15h.01M18 15h.01",
  keyboard:
    "M5.5 5H18.5A3 3 0 0 1 21.5 8V16A3 3 0 0 1 18.5 19H5.5A3 3 0 0 1 2.5 16V8A3 3 0 0 1 5.5 5ZM6.5 9.5h.01M10.2 9.5h.01M13.8 9.5h.01M17.5 9.5h.01M8 14.5H16",
  lasso:
    "M21.5 10.4A9.5 6.9 0 0 1 20.4 13M18.3 15A9.5 6.9 0 0 1 15.7 16.2M12.8 16.7A9.5 6.9 0 0 1 10 16.5M7.2 15.8A9.5 6.9 0 0 1 4.8 14.3M3 12A9.5 6.9 0 0 1 2.5 9.2M3.6 6.6A9.5 6.9 0 0 1 5.7 4.6M8.3 3.4A9.5 6.9 0 0 1 11.2 2.9M14 3.1A9.5 6.9 0 0 1 16.8 3.8M19.2 5.3A9.5 6.9 0 0 1 21 7.6M9.4 16.4a2 2 0 1 1-4 0a2 2 0 1 1 4 0ZM6 18c-1 4 6 5 7 2",
  line: "M4 20 20 4",
  list: "M3 5H21M3 12H16M3 19H19",
  marker: "M8 12 17 3l5 5-9 9-3 1-4-4ZM6 14l-3 4 4 2 3-2M3 21H12M9 11l5 5",
  more: "M5 12h.01M12 12h.01M19 12h.01",
  paper:
    "M6.5 2.5H14L19.5 8V19A2.5 2.5 0 0 1 17 21.5H6.5A2.5 2.5 0 0 1 4 19V5A2.5 2.5 0 0 1 6.5 2.5ZM14 2.5V8H19.5M8 13H15.5M8 17H13",
  pen: "M3 21 5 9l9-4 5 5-4 9ZM14 5l3-3 5 5-3 3M3 21l6-6M8.5 13.5a2 2 0 1 0 4 0a2 2 0 1 0-4 0Z",
  plus: "M12 4V20M4 12H20",
  rect: "M4.5 5H19.5A1.5 1.5 0 0 1 21 6.5V17.5A1.5 1.5 0 0 1 19.5 19H4.5A1.5 1.5 0 0 1 3 17.5V6.5A1.5 1.5 0 0 1 4.5 5Z",
  redo: "M16 4l5 5-5 5M20 9H10a6 6 0 0 0 0 12",
  save: "M12 3V14M7.5 9.5 12 14l4.5-4.5M4 15.5V18A2.5 2.5 0 0 0 6.5 20.5H17.5A2.5 2.5 0 0 0 20 18V15.5",
  send: "M12 20V4M5 11l7-7 7 7",
  shapes:
    "M8.5 15H5A2 2 0 0 1 3 13V5A2 2 0 0 1 5 3H13A2 2 0 0 1 15 5V8.5M15 8.5a6.5 6.5 0 1 1 0 13a6.5 6.5 0 1 1 0-13Z",
  sidebar:
    "M6.5 4H17.5A3.5 3.5 0 0 1 21 7.5V16.5A3.5 3.5 0 0 1 17.5 20H6.5A3.5 3.5 0 0 1 3 16.5V7.5A3.5 3.5 0 0 1 6.5 4ZM9 4V20",
  sketch: "M2 18C9-3 16 0 7 13s6-8 8-3-7 15 1 9l6-5",
  stop: "M8.5 6.5H15.5A2 2 0 0 1 17.5 8.5V15.5A2 2 0 0 1 15.5 17.5H8.5A2 2 0 0 1 6.5 15.5V8.5A2 2 0 0 1 8.5 6.5Z",
  trash: "M3 6H21M5 6 6 21H18L19 6M9 5V3H15V5M10 10V17M14 10V17",
  triangle: "M12 3 22 20H2Z",
  tuck: "M9 3V9H3M15 3V9H21M3 15H9V21M21 15H15V21",
  undo: "M8 4 3 9l5 5M4 9H14a6 6 0 0 1 0 12",
};

export type IconName = keyof typeof ICONS;
export type GlyphName = keyof typeof GLYPHS;

function drawing(viewBox: string, d: string): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", viewBox);
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(SVG, "path");
  path.setAttribute("d", d);
  svg.append(path);
  return svg;
}

export function icon(name: IconName): SVGSVGElement {
  const svg = drawing("0 0 24 24", ICONS[name]);
  svg.dataset.icon = name;
  return svg;
}

/** The mark of an agent, or a terminal for one without a mark. */
export function agentMark(agent: string): SVGSVGElement {
  const svg = drawing("0 0 24 24", agents[agent] ?? ICONS.terminal);
  svg.dataset.icon = agent;
  return svg;
}

export function glyph(name: GlyphName): SVGSVGElement {
  const svg = drawing("0 0 24 24", GLYPHS[name]);
  svg.dataset.glyph = name;
  return svg;
}

/** The K. It shows the logo itself, or its outline where the screen has no colors. */
export function mark(): SVGSVGElement {
  const [, ...letter] = icons.brand.match(/M[^M]+/g)!;
  const svg = drawing("7 7 9.8 10", letter.join(""));
  svg.classList.add("mark");
  return svg;
}
