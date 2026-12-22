export interface Area {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Pictures {
  pictures(): Promise<number>;
  picture(index: number): Promise<Area>;
}

export function areaOf(element: Element): Area {
  const rect = element.getBoundingClientRect();
  return {
    x: rect.left + window.scrollX,
    y: rect.top + window.scrollY,
    width: rect.width,
    height: rect.height,
  };
}

export async function settled(pause = 0): Promise<void> {
  await document.fonts.ready;
  if (pause > 0) await new Promise((done) => setTimeout(done, pause));
  await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
}

/** Shows the bytes of a picture, and lets them go once the page has them. */
export async function showPicture(image: HTMLImageElement, bytes: Uint8Array): Promise<void> {
  const url = URL.createObjectURL(new Blob([bytes as Uint8Array<ArrayBuffer>]));
  try {
    await new Promise((shown, failed) => {
      image.onload = shown;
      image.onerror = () => failed(new Error("This picture cannot be shown."));
      image.src = url;
    });
  } finally {
    URL.revokeObjectURL(url);
  }
}
