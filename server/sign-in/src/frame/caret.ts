import type { Box } from "./carry";

interface Metrics {
  type: string;
  font: string;
  spacing: string;
  left: number;
  right: number;
  top: number;
  height: number;
  cell: number;
  dot: number;
}

let ruler: CanvasRenderingContext2D | null | undefined;

function widthOf(text: string, font: string, spacing: string): number {
  ruler ??= document.createElement("canvas").getContext("2d");
  if (!ruler) return 0;
  ruler.font = font;
  if ("letterSpacing" in ruler) ruler.letterSpacing = spacing === "normal" ? "0px" : spacing;
  return ruler.measureText(text).width;
}

function dotWidth(font: string, spacing: string): number {
  const probe = document.createElement("input");
  probe.type = "password";
  probe.tabIndex = -1;
  probe.autocomplete = "off";
  probe.setAttribute("aria-hidden", "true");
  probe.value = "0000000000";
  probe.style.cssText = `position:absolute;visibility:hidden;width:1px;padding:0;border:0;font:${font};letter-spacing:${spacing}`;
  document.body.appendChild(probe);
  const wide = probe.scrollWidth;
  probe.remove();
  return wide > 10 ? wide / 10 : widthOf("•", font, spacing);
}

function measure(field: HTMLInputElement): Metrics {
  const style = getComputedStyle(field);
  const size = Number.parseFloat(style.fontSize) || 15;
  const font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
  const spacing = style.letterSpacing;
  const px = (value: string) => Number.parseFloat(value) || 0;
  const above = px(style.borderTopWidth) + px(style.paddingTop);
  const below = px(style.borderBottomWidth) + px(style.paddingBottom);
  const height = Math.round(size * 1.3);
  return {
    type: field.type,
    font,
    spacing,
    left: px(style.borderLeftWidth) + px(style.paddingLeft),
    right: px(style.borderRightWidth) + px(style.paddingRight),
    top: above + (field.offsetHeight - above - below - height) / 2,
    height,
    cell: widthOf("0", font, spacing) || size * 0.6,
    dot: field.type === "password" ? dotWidth(font, spacing) : 0,
  };
}

/** Where the caret of a field stands on the page. */
export class Caret {
  readonly field: HTMLInputElement;
  private metrics: Metrics | null = null;

  constructor(field: HTMLInputElement) {
    this.field = field;
  }

  /** The field looks different now. */
  measureAgain() {
    this.metrics = null;
  }

  box(): Box | null {
    const { field } = this;
    const host = field.closest("[data-cursor-host]");
    if (host) {
      const slot = host.querySelector("[data-cursor-slot]")?.getBoundingClientRect();
      return slot?.width && slot.height
        ? { x: slot.left + scrollX, y: slot.top + scrollY, w: slot.width, h: slot.height }
        : null;
    }
    if (this.metrics?.type !== field.type) this.metrics = measure(field);
    const { metrics } = this;
    const box = field.getBoundingClientRect();
    if (box.width === 0) return null;
    const end =
      (field.selectionDirection === "backward" ? field.selectionStart : field.selectionEnd) ??
      field.value.length;
    const typed = metrics.dot
      ? metrics.dot * end
      : widthOf(field.value.slice(0, end), metrics.font, metrics.spacing);
    const x = Math.min(
      Math.max(metrics.left + typed - field.scrollLeft, metrics.left),
      box.width - metrics.right,
    );
    return {
      x: box.left + scrollX + x,
      y: box.top + scrollY + metrics.top,
      w: metrics.cell,
      h: metrics.height,
    };
  }

  /** Something on the page still carries the field to another place. */
  isCarried(): boolean {
    return document
      .getAnimations()
      .some(
        ({ effect, playState }) =>
          playState === "running" &&
          effect instanceof KeyframeEffect &&
          effect.target?.contains(this.field) &&
          effect.getTiming().iterations !== Infinity &&
          effect.getKeyframes().some((key) => key.transform || key.width || key.height),
      );
  }
}
