export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

interface Carry {
  t: number;
  /** The width of the window. In a different one, nothing would fit. */
  vw: number;
  title: string;
  shell: (Box & { r: number }) | null;
  cursor: Box | null;
}

declare global {
  interface Window {
    kodosiCarry?: Carry | null;
  }
}

/** What the last page left for this one. index.html took it and drew its card and its cursor. */
export const carry = window.kodosiCarry ?? null;

export function handOver(shell: Element | null, cursor: Box | null, title: string) {
  const box = shell?.getBoundingClientRect();
  const left: Carry = {
    t: Date.now(),
    vw: innerWidth,
    title,
    shell:
      shell && box && box.bottom > 0 && box.top < innerHeight
        ? {
            x: box.left,
            y: box.top,
            w: box.width,
            h: box.height,
            r: Number.parseFloat(getComputedStyle(shell).borderTopLeftRadius),
          }
        : null,
    cursor,
  };
  try {
    sessionStorage.setItem("kodosi.carry", JSON.stringify(left));
  } catch {}
}
