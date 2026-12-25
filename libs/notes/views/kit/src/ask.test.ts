import { expect, test } from "bun:test";
import { AskStore } from "./ask";
import { bytesToBase64 } from "./attachments";
import { buildAppendedSection, canonicalPage, type Page } from "./editor";
import { PAGE, pack, WIDE } from "./ink";
import { parse } from "./lines";
import { pencil, readSketch } from "./pencil";
import { growRunway, reanchor, restBlockSize } from "./writing";

test("appending an AI text and sketch reply lands below handwritten ink without moving or covering strokes", () => {
  // Simulate test ink written past the first screen while typed text is still 1 empty line.
  const pen = { width: 4 };
  const topStroke = {
    ...pack(1, pen, [
      { x: 100, y: 80, p: 0.5 },
      { x: 320, y: 120, p: 0.6 },
    ]),
    row: 0,
  };
  const pastScreenStroke = {
    ...pack(2, pen, [
      { x: 140, y: 1320, p: 0.5 },
      { x: 460, y: 1440, p: 0.6 },
    ]),
    row: 0,
  };
  const before: Page = {
    lines: [{ kind: "text", text: "" }],
    inks: { [PAGE]: { height: WIDE, strokes: [topStroke, pastScreenStroke] } },
    files: {},
  };

  // Build a real .ink.svg reply with pencil.ts and parse it safely.
  const drawing = pencil(420, 7);
  drawing.line([80, 120], [520, 120], 3, "#1f2937", 0);
  drawing.polygon(
    [
      [120, 180],
      [340, 180],
      [340, 320],
      [120, 320],
    ],
    "#f8f3e8",
    2.4,
  );
  const sketch = readSketch(drawing.svg());
  expect(sketch).toBeDefined();

  const leadingPx = 28;
  const textBottomPx = 28;
  const inkBottomPx = 1440;
  const built = buildAppendedSection(
    before,
    {
      heading: "Dosi",
      text: "Here is the verified layout:\n- Step 1\n- Step 2",
      sketch,
    },
    { inkBottomPx, textBottomPx, leadingPx, tasks: true, sketchId: "reply001" },
  );
  expect(built).toBeDefined();

  // Spacer lines must place the new section cleanly below inkBottomPx (no overlapping ink).
  const spacersPx = built!.startLine * leadingPx;
  expect(spacersPx).toBeGreaterThan(inkBottomPx);

  // Reanchoring must preserve every handwritten stroke at row 0 untouched.
  const anchored = reanchor(before.inks[PAGE]!, before.lines, built!.lines);
  expect(anchored).toBe(before.inks[PAGE]!);
  expect(anchored.strokes).toEqual([topStroke, pastScreenStroke]);

  // Canonical page includes the heading, reply text, and parsed sketch block.
  const next = canonicalPage(built!.lines, built!.inks, built!.files);
  expect(next.inks.reply001?.sketch?.length).toBeGreaterThan(0);
  expect(next.lines.some((line) => line.kind === "h3" && line.text === "Dosi")).toBe(true);
  expect(next.lines.some((line) => line.kind === "ink" && line.text === "reply001")).toBe(true);
});

test("scrolling down automatically grows paper runway without needing a manual button", () => {
  const initialTail = restBlockSize(28, 0, 900, 0);
  expect(initialTail).toBeGreaterThanOrEqual(765);

  // At scrollTop 0, runway does not grow spuriously.
  expect(growRunway(0, 0, 900, 1600)).toBe(0);

  // Scrolling near the bottom automatically extends paper runway.
  const firstGrow = growRunway(0, 500, 900, 1600);
  expect(firstGrow).toBeGreaterThan(0);
  const secondGrow = growRunway(firstGrow, 1200, 900, 1600 + firstGrow);
  expect(secondGrow).toBeGreaterThan(firstGrow);

  // Writing further down than text height also extends rest block size below the lowest stroke.
  const withDeepInk = restBlockSize(28, 2200, 900, 0);
  expect(withDeepInk).toBeGreaterThan(2200 - 28 + 700);
});

test("inline Ask replies stay strictly isolated by requestId and originating note", () => {
  const store = new AskStore();
  const drawing = pencil(360, 11);
  drawing.line([40, 80], [420, 80], 2.5, "#111111", 0);
  const svgBase64 = bytesToBase64(new TextEncoder().encode(drawing.svg()));

  store.start({
    requestId: "req-note-a",
    leaf: "page:note-a",
    targetId: "dosi",
    targetName: "Dosi",
    text: "Solve my handwritten integral",
    sketch: true,
    ink: "iVBORw0KGgoAAAANSUhEUg==",
  });

  // Switching to Note B hides Note A's working job and refuses apply.
  expect(store.currentFor("page:note-b")).toBeUndefined();
  expect(store.canApply("req-note-a", "page:note-b")).toBeUndefined();

  // An unrelated concurrent chat reply (different requestId) is ignored.
  expect(
    store.update({
      requestId: "req-other-chat",
      status: "done",
      text: "Unrelated chat reply",
    }),
  ).toBeUndefined();
  expect(store.currentFor("page:note-a")?.status).toBe("working");

  // Note A's real reply arrives while user is still viewing Note B.
  const updated = store.update({
    requestId: "req-note-a",
    status: "done",
    text: "x^3 / 3 + C",
    artwork: { name: "solution.ink.svg", mime: "image/svg+xml", data: svgBase64 },
  });
  expect(updated?.parsedSketch?.paths.length).toBeGreaterThan(0);

  // Still strictly refused on Note B, ready only on Note A.
  expect(store.canApply("req-note-a", "page:note-b")).toBeUndefined();
  const ready = store.canApply("req-note-a", "page:note-a");
  expect(ready?.replyText).toBe("x^3 / 3 + C");

  // Malicious SVG scripts are stripped/rejected by readSketch.
  store.start({
    requestId: "req-xss",
    leaf: "page:note-b",
    targetId: "dosi",
    targetName: "Dosi",
    text: "Draw",
    sketch: true,
  });
  const badSvg = bytesToBase64(
    new TextEncoder().encode(
      '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>',
    ),
  );
  const bad = store.update({
    requestId: "req-xss",
    status: "done",
    artwork: { name: "evil.ink.svg", mime: "image/svg+xml", data: badSvg },
  });
  expect(bad?.parsedSketch).toBeUndefined();

  // Starting a fresh note section cleanly appends below existing typed lines too.
  const typedBefore: Page = {
    lines: parse("# Homework\n\nExisting paragraph"),
    inks: {},
    files: {},
  };
  const appended = buildAppendedSection(
    typedBefore,
    { heading: "Dosi", text: "Answer" },
    { inkBottomPx: 0, textBottomPx: 84, leadingPx: 28, tasks: true },
  );
  expect(appended?.lines.some((l) => l.kind === "hr")).toBe(true);
});
