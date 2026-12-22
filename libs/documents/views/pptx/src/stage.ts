import { type Client, colorOf, opensLink, showPicture } from "@documents/client";
import type { Peer } from "@documents/contract";
import Konva from "konva";
import type { Node as ProseNode } from "prosemirror-model";
import {
  assetsOf,
  type Deck,
  EMU_PER_PIXEL,
  type Fields,
  pixels,
  type Shape,
  type Slide,
  TURN_UNITS,
} from "./deck";
import { layOut, type Measure, TEXT_INSET } from "./layout";
import type { Place } from "./list";
import { colorIn, familyIn, type Link, linkTitle } from "./text";

/** What the stage shows, and who hears what someone does on it. */
export interface Scene {
  readonly deck: Deck | undefined;
  readonly slide: Slide | undefined;
  readonly selected: string | null;
  readonly people: readonly Peer[];
  readonly canEdit: boolean;
  /** The shape whose words are open for writing, so that the stage leaves them out. */
  readonly writes: string | null;
  wordsOf(shape: Shape): ProseNode;
  select(shape: string | null): void;
  moved(shape: Shape, fields: Fields): void;
  write(shape: Shape): void;
  follow(link: Link): void;
}

const INSET = 16;
const PEOPLE = "people";
const measurer = document.createElement("canvas").getContext("2d");

function widthOf(font: string, text: string): number {
  if (!measurer) return 0;
  measurer.font = font;
  return measurer.measureText(text).width;
}

/** A slide, drawn on a canvas. */
export class Stage {
  readonly element = document.createElement("div");
  private readonly canvas = document.createElement("div");
  private readonly scene: Scene;
  private readonly client: Client;
  private readonly pictures = new Map<string, Promise<HTMLImageElement | undefined>>();
  private stage: Konva.Stage | undefined;
  private layer: Konva.Layer | undefined;
  private handles: Konva.Transformer | undefined;
  /** Someone moves or turns a shape, and nothing may be drawn anew under the hand. */
  private held = false;

  constructor(scene: Scene, client: Client, resized: () => void) {
    this.scene = scene;
    this.client = client;
    this.element.className = "slides-stage";
    this.element.tabIndex = 0;
    this.element.append(this.canvas);
    new ResizeObserver(() => {
      this.fit();
      resized();
    }).observe(this.element);
  }

  private scale(): number {
    const deck = this.scene.deck;
    if (!deck) return 1;
    const width = (this.element.clientWidth - 2 * INSET) / pixels(deck.width);
    const height = (this.element.clientHeight - 2 * INSET) / pixels(deck.height);
    const scale = Math.min(width, height);
    return scale > 0 && Number.isFinite(scale) ? scale : 1;
  }

  private fit(): void {
    const { stage, element } = this;
    const deck = this.scene.deck;
    if (!stage || !deck || this.held || !element.clientWidth || !element.clientHeight) return;
    const scale = this.scale();
    if (stage.scaleX() === scale) return;
    stage.scale({ x: scale, y: scale });
    stage.size({ width: pixels(deck.width) * scale, height: pixels(deck.height) * scale });
  }

  /** Where the slide stands on the stage. */
  corner(): { left: number; top: number; scale: number } {
    const slide = this.drawn().getBoundingClientRect();
    const stage = this.element.getBoundingClientRect();
    return { left: slide.left - stage.left, top: slide.top - stage.top, scale: this.scale() };
  }

  /** The slide itself, without the room around it. */
  drawn(): Element {
    return this.canvas.querySelector(".konvajs-content") ?? this.canvas;
  }

  /** The slide with all its pictures is there. */
  async ready(): Promise<void> {
    await Promise.all(this.pictures.values());
  }

  letGo(): void {
    this.held = false;
  }

  draw(): void {
    if (this.held) return;
    this.stage?.destroy();
    this.stage = undefined;
    this.layer = undefined;
    const { deck, slide, canEdit } = this.scene;
    // Only this slide needs the pixels of its pictures. The client keeps the bytes of the others.
    const shown = assetsOf(slide ? [slide] : []);
    for (const asset of this.pictures.keys()) if (!shown.has(asset)) this.pictures.delete(asset);
    if (!deck || !slide) return;
    const scale = this.scale();
    const width = pixels(deck.width);
    const height = pixels(deck.height);
    const stage = new Konva.Stage({
      container: this.canvas as HTMLDivElement,
      width: width * scale,
      height: height * scale,
      scaleX: scale,
      scaleY: scale,
    });
    const layer = new Konva.Layer();
    stage.add(layer);
    this.stage = stage;
    this.layer = layer;
    const fill = this.color(slide.background) ?? "#ffffff";
    layer.add(new Konva.Rect({ width, height, fill, listening: false }));
    for (const shape of slide.behind) layer.add(this.shape(shape, false));
    for (const shape of slide.shapes.toSorted((left, right) => left.order - right.order)) {
      layer.add(this.shape(shape, canEdit));
    }
    this.handles = new Konva.Transformer({
      keepRatio: false,
      ignoreStroke: true,
      flipEnabled: false,
    });
    layer.add(this.handles);
    this.choose();
    stage.on("click tap", ({ target }) => {
      if (target === stage || !target.findAncestor(".editable", true)) this.scene.select(null);
    });
    this.showPeople();
  }

  /** Puts the handles on the selected shape. */
  choose(): void {
    const { selected, writes } = this.scene;
    const node =
      selected && !writes
        ? this.layer?.findOne((node: Konva.Node) => node.id() === selected)
        : undefined;
    this.handles?.nodes(node ? [node] : []);
  }

  showPeople(): void {
    const { slide, people } = this.scene;
    const layer = this.layer;
    if (!layer || !slide) return;
    for (const mark of layer.find(`.${PEOPLE}`)) mark.destroy();
    for (const { place, person, name } of people) {
      const at = place as Place | null;
      const shape = slide.shapes.find(({ id }) => id === at?.shape);
      if (at?.slide !== slide.id || !shape) continue;
      const color = colorOf(person);
      const mark = new Konva.Group({ name: PEOPLE, ...placeOf(shape), listening: false });
      const size = { width: pixels(shape.width), height: pixels(shape.height) };
      mark.add(new Konva.Rect({ ...size, stroke: color, strokeWidth: 2 }));
      mark.add(new Konva.Text({ y: -16, text: name, fontSize: 12, fill: color }));
      layer.add(mark);
    }
    layer.batchDraw();
  }

  private color(value: string | null | undefined): string | undefined {
    return colorIn(this.scene.deck?.theme, value);
  }

  private shape(shape: Shape, editable: boolean): Konva.Group {
    const group = new Konva.Group({
      id: shape.id,
      name: editable ? "editable" : "behind",
      ...placeOf(shape),
      draggable: editable,
    });
    const width = pixels(shape.width);
    const height = pixels(shape.height);
    const [x, y] = [width / 2, height / 2];
    const cornerRadius = shape.geometry === "roundRect" ? Math.min(width, height) / 6 : 0;
    const body =
      shape.geometry === "ellipse"
        ? new Konva.Ellipse({ x, y, radiusX: x, radiusY: y })
        : new Konva.Rect({ width, height, cornerRadius });
    body.fill(this.color(shape.fill) ?? "transparent");
    const stroke = this.color(shape.line);
    if (stroke) body.stroke(stroke);
    group.add(body);
    if (shape.asset) group.add(this.picture(shape.asset, width, height));
    if (shape.text && shape.id !== this.scene.writes) group.add(this.words(shape, width, height));
    if (editable) this.bind(group, shape);
    if (shape.link) this.linkOn(group, shape.link, editable);
    return group;
  }

  private bind(group: Konva.Group, shape: Shape): void {
    group.on("click tap", () => this.scene.select(shape.id));
    group.on("dblclick dbltap", () => this.scene.write(shape));
    group.on("dragstart transformstart", () => {
      this.scene.select(shape.id);
      this.held = true;
    });
    group.on("dragend transformend", () => {
      if (!this.held) return;
      this.held = false;
      this.scene.moved(shape, {
        x: Math.round(group.x() * EMU_PER_PIXEL),
        y: Math.round(group.y() * EMU_PER_PIXEL),
        width: Math.round(shape.width * group.scaleX()),
        height: Math.round(shape.height * group.scaleY()),
        rotation: Math.round(group.rotation() * TURN_UNITS),
      });
    });
  }

  private linkOn(node: Konva.Node, link: Link, editing: boolean): void {
    const over = (cursor: string, title: string) => () => {
      this.canvas.style.cursor = cursor;
      this.canvas.title = title;
    };
    node.on("mouseenter", over("pointer", linkTitle(link)));
    node.on("mouseleave", over("", ""));
    node.on("click tap", (event) => {
      if (!opensLink(event.evt as MouseEvent, editing)) return;
      event.cancelBubble = true;
      this.scene.follow(link);
    });
  }

  private words(shape: Shape, width: number, height: number): Konva.Group {
    const theme = this.scene.deck?.theme;
    const measure: Measure = { width: widthOf, face: (font) => familyIn(theme, font) };
    const room = { width: width - 2 * TEXT_INSET, height: height - 2 * TEXT_INSET };
    const lines = layOut(this.scene.wordsOf(shape), room.width, room.height, shape.look, measure);
    const ink = this.color("scheme:tx1") ?? "#1a1a1a";
    const words = new Konva.Group({ x: TEXT_INSET, y: TEXT_INSET });
    const sceneFunc = (context: Konva.Context) => {
      for (const { baseline, pieces } of lines) {
        for (const piece of pieces) {
          context.setAttr("font", piece.font);
          context.setAttr("fillStyle", this.color(piece.color) ?? ink);
          context.fillText(piece.text, piece.x, baseline);
          if (piece.underline) context.fillRect(piece.x, baseline + 2, piece.width, 1);
        }
      }
    };
    words.add(new Konva.Shape({ listening: false, sceneFunc }));
    for (const { baseline, height, pieces } of lines) {
      for (const { link, x, width } of pieces) {
        if (!link) continue;
        const y = baseline - height;
        const area = new Konva.Rect({ x, y, width, height, fill: "transparent" });
        this.linkOn(area, link, this.scene.canEdit);
        words.add(area);
      }
    }
    return words;
  }

  private picture(asset: string, width: number, height: number): Konva.Image {
    const picture = new Konva.Image({ image: undefined, width, height, listening: false });
    const loading = this.pictures.get(asset) ?? this.load(asset);
    this.pictures.set(asset, loading);
    loading.then((image) => picture.image(image));
    return picture;
  }

  private async load(asset: string): Promise<HTMLImageElement | undefined> {
    try {
      const image = new Image();
      await showPicture(image, await this.client.asset(asset));
      await image.decode();
      return image;
    } catch (error) {
      if (this.pictures.has(asset) && this.canvas.isConnected) console.error(error);
      return undefined;
    }
  }
}

function placeOf(shape: Shape) {
  return { x: pixels(shape.x), y: pixels(shape.y), rotation: shape.rotation / TURN_UNITS };
}
