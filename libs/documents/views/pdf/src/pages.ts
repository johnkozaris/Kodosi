import * as pdfjs from "pdfjs-dist/legacy/build/pdf.mjs";
import type { Page, Rect } from "./file";

const MOST_PIXELS = 4096 * 4096;
const DATA = new URL("pdfjs/", document.baseURI);
const LOADING = {
  cMapUrl: new URL("cmaps/", DATA).href,
  standardFontDataUrl: new URL("standard_fonts/", DATA).href,
  wasmUrl: new URL("wasm/", DATA).href,
  iccUrl: new URL("iccs/", DATA).href,
  enableHWA: true,
  // pdf.js fetches through the page for custom URL schemes, which leaves ICC colours unconverted.
  useWorkerFetch: true,
  canvasMaxAreaInBytes: MOST_PIXELS * 4,
};

/** Pixels on the screen for a unit of the page. */
export const ACTUAL = pdfjs.PixelsPerInch.PDF_TO_CSS_UNITS;

export interface Annotation {
  subtype: string;
  fieldName?: string;
  fieldType?: string;
  fieldValue?: unknown;
  rect: Rect;
  checkBox?: boolean;
  radioButton?: boolean;
  exportValue?: string;
  options?: { exportValue: string; displayValue: string }[];
  url?: string;
  dest?: string | unknown[] | null;
}

/** A page on the screen. Its layer holds what someone can press or fill in. */
export interface Sheet {
  readonly id: string;
  readonly element: HTMLElement;
  readonly layer: HTMLElement;
  /** Known once the page came into view. */
  viewport?: pdfjs.PageViewport;
  annotations?: readonly Annotation[];
}

interface Drawing extends Sheet {
  page?: pdfjs.PDFPageProxy;
  canvas?: HTMLCanvasElement;
  layered: boolean;
  /** The scale of its picture. */
  scale: number | undefined;
  near: boolean;
}

export function sizeOf(page: Page): [width: number, height: number] {
  return page.rotation % 180 === 0 ? [page.width, page.height] : [page.height, page.width];
}

/** The pages of one version of the file, drawn as they come near. A new version gets new pages. */
export class Pages {
  readonly sheets: ReadonlyMap<string, Sheet>;
  /** The file is open, or could not be opened. */
  readonly opened: Promise<void>;
  private readonly drawings = new Map<string, Drawing>();
  private readonly order: readonly string[];
  private readonly area: HTMLElement;
  private readonly known: (sheet: Sheet) => void;
  private readonly visible: IntersectionObserver;
  private readonly held = new Set<Drawing>();
  private readonly layering = new Set<Promise<void>>();
  private readonly idle: (() => void)[] = [];
  private loading: pdfjs.PDFDocumentLoadingTask | undefined;
  private document: pdfjs.PDFDocumentProxy | undefined;
  private rendering: { drawing: Drawing; scale: number; task: pdfjs.RenderTask } | undefined;
  private working = false;
  private closed = false;
  private scale: number;
  /** While someone zooms, a picture of another scale is good enough. */
  private zooming = false;

  constructor(
    area: HTMLElement,
    pages: readonly Page[],
    scale: number,
    bytes: Promise<Uint8Array>,
    worker: pdfjs.PDFWorker,
    known: (sheet: Sheet) => void,
  ) {
    this.area = area;
    this.scale = scale;
    this.known = known;
    this.order = pages.map(({ id }) => id);
    this.sheets = this.drawings;
    this.visible = new IntersectionObserver((entries) => this.came(entries), {
      root: area,
      rootMargin: "100% 0px",
    });
    for (const page of pages) this.add(page);
    area.replaceChildren(...[...this.drawings.values()].map(({ element }) => element));
    this.opened = this.open(bytes, worker);
  }

  private add(page: Page): void {
    const [width, height] = sizeOf(page);
    const element = document.createElement("div");
    element.className = "pdf-page";
    element.dataset.page = page.id;
    element.style.width = `calc(var(--zoom) * ${width * ACTUAL}px)`;
    element.style.height = `calc(var(--zoom) * ${height * ACTUAL}px)`;
    const layer = element.appendChild(document.createElement("div"));
    layer.className = "pdf-layer";
    const state = { layered: false, scale: undefined, near: false };
    this.drawings.set(page.id, { id: page.id, element, layer, ...state });
    this.visible.observe(element);
  }

  private async open(bytes: Promise<Uint8Array>, worker: pdfjs.PDFWorker): Promise<void> {
    try {
      const data = (await bytes).slice();
      if (this.closed) return;
      this.loading = pdfjs.getDocument({ ...LOADING, worker, data });
      this.document = await this.loading.promise;
      this.wake();
    } catch (error) {
      if (!this.closed) console.error(error);
    }
  }

  /** Lets go of the file and of everything that was on its way. */
  async close(): Promise<void> {
    this.closed = true;
    this.document = undefined;
    this.visible.disconnect();
    this.rendering?.task.cancel();
    await this.loading?.destroy();
  }

  private came(entries: readonly IntersectionObserverEntry[]): void {
    for (const { target, isIntersecting } of entries) {
      const drawing = this.drawings.get((target as HTMLElement).dataset.page ?? "");
      if (!drawing) continue;
      drawing.near = isIntersecting;
      if (!isIntersecting) this.dropPicture(drawing);
    }
    this.wake();
  }

  zoomTo(scale: number): void {
    this.scale = scale;
    this.zooming = true;
    const { rendering } = this;
    if (rendering && rendering.scale !== scale && rendering.drawing.canvas) rendering.task.cancel();
  }

  /** Draws the pages anew at the scale that the zoom came to. */
  zoomed(): void {
    this.zooming = false;
    this.wake();
  }

  /** Lets pdf.js forget what it keeps of pages that are out of sight. */
  scrolled(): void {
    for (const drawing of this.held) if (!this.inView(drawing)) this.release(drawing);
  }

  /** Resolves once every page that is near is drawn. */
  async drawn(): Promise<void> {
    this.zoomed();
    if (this.working) await new Promise<void>((done) => this.idle.push(done));
    await Promise.all(this.layering);
  }

  private wake(): void {
    if (this.working) return;
    this.working = true;
    this.work().catch(console.error);
  }

  private async work(): Promise<void> {
    try {
      for (let next = this.next(); next; next = this.next()) await this.draw(next);
    } finally {
      this.working = false;
      for (const done of this.idle.splice(0)) done();
    }
  }

  /** The page that most needs drawing: the one with most of it in view, else the nearest one. */
  private next(): Drawing | undefined {
    if (!this.document) return undefined;
    const view = this.view();
    let next: Drawing | undefined;
    let least = Number.POSITIVE_INFINITY;
    for (const drawing of this.drawings.values()) {
      if (!drawing.near || (drawing.layered && !this.wantsPicture(drawing))) continue;
      const box = drawing.element.getBoundingClientRect();
      const shown = Math.min(box.bottom, view.bottom) - Math.max(box.top, view.top);
      const away = shown > 0 ? -shown : Math.max(box.top - view.bottom, view.top - box.bottom);
      if (away >= least) continue;
      least = away;
      next = drawing;
    }
    return next;
  }

  private wantsPicture({ near, scale, canvas }: Drawing): boolean {
    return near && scale !== this.scale && !(this.zooming && canvas);
  }

  private view(): { top: number; bottom: number } {
    const area = this.area.getBoundingClientRect();
    return { top: Math.max(area.top, 0), bottom: Math.min(area.bottom, window.innerHeight) };
  }

  private inView({ element }: Drawing): boolean {
    const box = element.getBoundingClientRect();
    const view = this.view();
    return box.bottom > view.top && box.top < view.bottom;
  }

  private async draw(drawing: Drawing): Promise<void> {
    const scale = this.wantsPicture(drawing) ? this.scale : undefined;
    const layers = !drawing.layered;
    drawing.layered = true;
    if (scale !== undefined) drawing.scale = scale;
    const page = await this.pageOf(drawing).catch((error: unknown) => {
      if (!this.closed) console.error(error);
      return undefined;
    });
    if (!page || this.closed) return;
    if (layers) {
      const layered = this.drawLayers(drawing, page)
        .catch((error: unknown) => {
          if (!this.closed) console.error(error);
        })
        .finally(() => this.layering.delete(layered));
      this.layering.add(layered);
    }
    if (scale !== undefined) await this.drawPicture(drawing, page, scale);
    if (!this.inView(drawing)) this.release(drawing);
  }

  private async pageOf(drawing: Drawing): Promise<pdfjs.PDFPageProxy | undefined> {
    const page = await (drawing.page ?? this.document?.getPage(this.order.indexOf(drawing.id) + 1));
    if (page) drawing.page = page;
    return page;
  }

  private async drawLayers(drawing: Drawing, page: pdfjs.PDFPageProxy): Promise<void> {
    const viewport = page.getViewport({ scale: ACTUAL });
    const text = document.createElement("div");
    text.className = "textLayer";
    text.style.setProperty("--total-scale-factor", `calc(var(--zoom) * ${ACTUAL})`);
    drawing.element.insertBefore(text, drawing.layer);
    const textContentSource = page.streamTextContent();
    await new pdfjs.TextLayer({ textContentSource, container: text, viewport }).render();
    const annotations = (await page.getAnnotations()) as Annotation[];
    if (this.closed) return;
    drawing.viewport = viewport;
    drawing.annotations = annotations;
    this.known(drawing);
  }

  private async drawPicture(
    drawing: Drawing,
    page: pdfjs.PDFPageProxy,
    scale: number,
  ): Promise<void> {
    const viewport = page.getViewport({ scale: ACTUAL * scale });
    const most = Math.sqrt(MOST_PIXELS / (viewport.width * viewport.height));
    const ratio = Math.min(window.devicePixelRatio || 1, most);
    const canvas = document.createElement("canvas");
    canvas.width = Math.floor(viewport.width * ratio);
    canvas.height = Math.floor(viewport.height * ratio);
    const task = page.render({ canvas, viewport, transform: [ratio, 0, 0, ratio, 0, 0] });
    this.rendering = { drawing, scale, task };
    this.held.add(drawing);
    try {
      await task.promise;
    } catch (error) {
      if (!(error instanceof pdfjs.RenderingCancelledException)) console.error(error);
      else if (drawing.scale === scale) drawing.scale = undefined;
      return;
    } finally {
      this.rendering = undefined;
    }
    drawing.canvas?.remove();
    drawing.canvas = canvas;
    drawing.element.prepend(canvas);
  }

  private dropPicture(drawing: Drawing): void {
    if (this.rendering?.drawing === drawing) this.rendering.task.cancel();
    drawing.canvas?.remove();
    delete drawing.canvas;
    drawing.scale = undefined;
    this.release(drawing);
  }

  private release(drawing: Drawing): void {
    if (this.held.delete(drawing)) drawing.page?.cleanup();
  }

  /** The page in the middle of the view. */
  middle(): string | undefined {
    const area = this.area.getBoundingClientRect();
    const middle = area.top + area.height / 2;
    let nearest: string | undefined;
    let distance = Number.POSITIVE_INFINITY;
    for (const { id, element } of this.drawings.values()) {
      const box = element.getBoundingClientRect();
      const away = Math.max(0, box.top - middle, middle - box.bottom);
      if (away >= distance) continue;
      distance = away;
      nearest = id;
    }
    return nearest;
  }

  /** Scrolls to the place that a link in the file names. */
  async goTo(link: Annotation["dest"]): Promise<void> {
    const file = this.document;
    const place = typeof link === "string" ? await file?.getDestination(link) : link;
    const target = place?.[0];
    if (!file || !place || target === undefined || target === null) return;
    const index =
      typeof target === "number"
        ? target
        : await file.getPageIndex(target as Parameters<typeof file.getPageIndex>[0]);
    const drawing = this.drawings.get(this.order[index] ?? "");
    if (!drawing) return;
    const kind = (place[1] as { name?: string } | null | undefined)?.name;
    const top = kind === "XYZ" ? place[3] : kind === "FitH" || kind === "FitBH" ? place[2] : null;
    let down = 0;
    if (typeof top === "number") {
      const page = await file.getPage(index + 1);
      down = page.getViewport({ scale: ACTUAL }).convertToViewportPoint(0, top)[1] ?? 0;
    }
    if (this.closed) return;
    const box = drawing.element.getBoundingClientRect();
    const area = this.area.getBoundingClientRect();
    this.area.scrollTop += box.top - area.top + Math.max(0, down) * this.scale;
  }
}
