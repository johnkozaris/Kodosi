import { icons } from "./generated/icons";

const SVG = "http://www.w3.org/2000/svg";

const ICONS = {
  ...icons,
  redo: icons.undo,
  toolsBottom: icons.toolsTop,
  tag: "M3 3H13L22 12L12 22L3 13ZM5 5V12.17L12 19.17L19.17 12L12.17 5ZM7 7V10H10V7Z",
  numbered: "M3 4H6V10H4V6H3ZM3 13H8V17H5V18H8V20H3V15.5H6V15H3ZM10 6H21V8H10ZM10 15H21V17H10Z",
  marker:
    "M5 14L16 3Q17 2 18 3L21 6Q22 7 21 8L10 19ZM7.83 14L10 16.17L19.17 7L17 4.83ZM5.5 16L8 18.5L6.5 20H1.5ZM12 19H21V21H12Z",
  fineliner: "M12 2L18 13L15 22H9L6 13ZM9 12H15L12 6.5ZM8.5 14L10.5 20H13.5L15.5 14Z",
  lasso:
    "M12 3C6 3 2 5.6 2 10C2 13.3 4.4 15.6 8 16.5Q7.4 20.6 12.5 22L13 20Q9.8 19.2 10 16.9L12 17C18 17 22 14.4 22 10C22 5.6 18 3 12 3ZM12 5C17 5 20 7 20 10C20 13 17 15 12 15C7 15 4 13 4 10C4 7 7 5 12 5Z",
  returnOnce:
    "M4 6L8 3H10V13H13V15H4V13H8V5.5L5.2 7.6ZM18 6H20V15Q20 21 14 21H8V19H14Q18 19 18 15Z",
  shapeLine: "M4 18.6L18.6 4L20 5.4L5.4 20Z",
  shapeArrow: "M4 18.6L16.6 6H10V4H20V14H18V7.4L5.4 20Z",
  shapeRect: "M3 4H21V20H3ZM5 6V18H19V6Z",
  shapeCircle: "M12 3A9 9 0 1 1 12 21A9 9 0 1 1 12 3ZM12 5A7 7 0 1 0 12 19A7 7 0 1 0 12 5Z",
  shapeTriangle: "M12 3L22 21H2ZM12 7.1L5.4 19H18.6Z",
  shapeDiamond: "M12 2L22 12L12 22L2 12ZM12 4.8L4.8 12L12 19.2L19.2 12Z",
};

/** The tools over the page are drawn in lines, larger and lighter than the icons of a list. */
const GLYPHS = {
  close: "M5 5 19 19M5 19 19 5",
  down: "M6 9l6 6 6-6",
  fold: "M5 6l7 7 7-7M5 19H19",
  send: "M12 20V4M5 11l7-7 7 7",
  sketch: "M2 18C9-3 16 0 7 13s6-8 8-3-7 15 1 9l6-5",
  stop: "M8.5 6.5H15.5A2 2 0 0 1 17.5 8.5V15.5A2 2 0 0 1 15.5 17.5H8.5A2 2 0 0 1 6.5 15.5V8.5A2 2 0 0 1 8.5 6.5Z",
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
