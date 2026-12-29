import { expect, spyOn, test } from "bun:test";
import type { Changed, ToClient, ToDocument } from "@documents/contract";
import { Client, type Editor, type Pipe, type Sent } from "./client";
import { encodeAssetRequest } from "./frame";
import { Outbox } from "./outbox";

class TestPipe implements Pipe {
  readonly sent: ToDocument[] = [];
  readonly requested: Uint8Array[] = [];
  private handler: (frame: Uint8Array) => Promise<void> | void = () => {};

  send(frame: Uint8Array): void {
    if (frame[0] === 2) this.requested.push(frame);
    else {
      const data = frame.slice(1);
      this.sent.push(
        JSON.parse(new TextDecoder().decode(frame[0] === 1 ? Bun.gunzipSync(data) : data)),
      );
    }
  }

  onMessage(handler: (frame: Uint8Array) => Promise<void> | void): void {
    this.handler = handler;
  }

  async deliverAsset(hash: string, bytes: number[]): Promise<void> {
    await this.handler(new Uint8Array([...encodeAssetRequest(hash), ...bytes]));
  }

  async deliver(message: ToClient): Promise<void> {
    const json = new TextEncoder().encode(JSON.stringify(message));
    const frame = new Uint8Array(json.length + 1);
    frame.set(json, 1);
    await this.handler(frame);
  }
}

class OutboxEditor implements Editor {
  readonly outbox = new Outbox<{ kind: string }>();
  dropped = false;
  choose: ((mine: boolean) => void) | undefined;
  readonly status = {
    away() {},
    closed() {},
    copied() {},
    edited() {},
    joined() {},
    peers() {},
    saved: (_waits: boolean, choose?: (mine: boolean) => void) => {
      this.choose = choose;
    },
  };

  load(_snapshot: unknown, _person: unknown, sent: Sent): void {
    this.dropped = this.outbox.loaded(sent) || this.dropped;
  }

  apply(_changed: Changed, own: boolean): void {
    if (own) this.outbox.answered();
  }

  batch(): unknown | null {
    return this.outbox.batch();
  }

  peers(): void {}
  closed(): void {}
}

function kindsOf(pipe: TestPipe): unknown[] {
  return pipe.sent.map((message) =>
    message.type === "change" ? (message.body as { kind: string }).kind : message.type,
  );
}

function joined(
  rev: number,
  seq: number | null = 0,
  epoch = 7,
  canEdit = true,
): Extract<ToClient, { type: "joined" }> {
  return {
    type: "joined",
    id: "ana",
    name: "Ana",
    canEdit,
    recovery: false,
    epoch,
    rev,
    seq,
    peers: [],
    catchup: { kind: "snapshot", snapshot: {} },
  };
}

function attach(client: Client): TestPipe {
  const pipe = new TestPipe();
  client.attach(pipe);
  return pipe;
}

async function open(rev = 0) {
  const editor = new OutboxEditor();
  const client = new Client();
  client.use(editor);
  const pipe = attach(client);
  await pipe.deliver(joined(rev));
  return { editor, client, pipe };
}

test("a batch that the document refused goes no more, and what came after it goes on", async () => {
  const { editor, client, pipe } = await open();
  editor.outbox.add({ kind: "refused" });
  const sent = client.pull();
  editor.outbox.add({ kind: "after" });
  await sent;
  await pipe.deliver({ type: "refused", seq: 1, reason: "invalid" });
  await pipe.deliver(joined(0));
  expect(kindsOf(pipe)).toEqual(["join", "refused", "join", "after"]);
  expect(editor.dropped).toBe(true);
});

test("a batch that the document took goes once, and what came after it goes on the snapshot", async () => {
  const { editor, client } = await open();
  editor.outbox.add({ kind: "taken" });
  const sent = client.pull();
  editor.outbox.add({ kind: "after" });
  await sent;
  client.detach();
  const again = attach(client);
  await again.deliver(joined(1, 1, 8));
  expect(kindsOf(again)).toEqual(["join", "after"]);
  expect(editor.dropped).toBe(false);
});

test("a page that is left waits until the file has its last edit, or the connection is gone", async () => {
  const { editor, client, pipe } = await open();
  const join = pipe.sent[0];
  const id = join?.type === "join" ? join.client : "";
  const answer = (seq: number): ToClient => ({
    type: "changed",
    author: "Ana",
    client: id,
    seq,
    rev: seq,
    body: {},
  });
  editor.outbox.add({ kind: "first" });
  const sent = client.pull();
  editor.outbox.add({ kind: "last" });
  await sent;
  let left = 0;
  const leave = () => client.settled().then(() => left++);
  const leaving = leave();
  await pipe.deliver(answer(1));
  while (pipe.sent.length < 3) await Bun.sleep(0);
  expect(left).toBe(0);
  await pipe.deliver(answer(2));
  await leaving;
  editor.outbox.add({ kind: "unsent" });
  const gone = leave();
  client.detach();
  await gone;
  expect(left).toBe(2);
});

test("the choice of a version goes out after everything that was written until then", async () => {
  const { editor, client, pipe } = await open();
  const join = pipe.sent[0];
  const id = join?.type === "join" ? join.client : "";
  await pipe.deliver({ type: "saved", rev: 0, waits: true, asks: true });
  editor.outbox.add({ kind: "last" });
  await client.pull();
  editor.choose?.(true);
  await Bun.sleep(0);
  expect(kindsOf(pipe)).toEqual(["join", "last"]);
  const answer = { author: "Ana", client: id, seq: 1, rev: 1, body: {} };
  await pipe.deliver({ type: "changed", ...answer });
  await Bun.sleep(0);
  expect(pipe.sent.at(-1)).toEqual({ type: "settle", mine: true });
  await pipe.deliver({ type: "saved", rev: 1, waits: false, asks: false });
  expect(editor.choose).toBeUndefined();

  const reader = await open(1);
  await reader.pipe.deliver({ ...joined(1, 0, 7, false) });
  await reader.pipe.deliver({ type: "saved", rev: 0, waits: true, asks: true });
  expect(reader.editor.choose).toBeUndefined();
});

test("what is being typed in a cell is finished before a snapshot takes the place of the editor", async () => {
  const editor = new OutboxEditor();
  const typing = Object.assign(editor, {
    leave: async () => {
      await Promise.resolve();
      editor.outbox.add({ kind: "typed" });
    },
  });
  const client = new Client();
  client.use(typing);
  const pipe = attach(client);
  await pipe.deliver(joined(3));
  expect(pipe.sent.at(-1)).toMatchObject({ type: "change", base: 3, body: { kind: "typed" } });
});

test("an edit encoded during reconnect waits for the new document to join", async () => {
  const { editor, client } = await open();
  editor.outbox.add({ kind: "still mine" });
  client.pull();
  client.detach();
  const again = new TestPipe();
  await client.attach(again);
  expect(again.sent.map((message) => message.type)).toEqual(["join"]);
  await again.deliver(joined(1, null, 8));
  expect(kindsOf(again)).toEqual(["join", "still mine"]);
});

test("a slow compressed change cannot cross a reload on the same pipe", async () => {
  const { editor, client, pipe } = await open(1);
  const resume = Promise.withResolvers<void>();
  const compressed = Promise.withResolvers<void>();
  const read = Response.prototype.arrayBuffer;
  const encoding = spyOn(Response.prototype, "arrayBuffer").mockImplementationOnce(async function (
    this: Response,
  ) {
    const bytes = await read.call(this);
    compressed.resolve();
    await resume.promise;
    return bytes;
  });
  try {
    editor.outbox.add({ kind: "large edit".repeat(2048) });
    const sending = client.pull();
    expect(encoding).toHaveBeenCalledTimes(1);
    await compressed.promise;
    const snapshot = joined(2, 0, 8, false);
    await pipe.deliver({ ...snapshot, catchup: { kind: "missed", changes: [] } });
    await pipe.deliver(snapshot);
    resume.resolve();
    await sending;
    expect(pipe.sent.map((message) => message.type)).toEqual(["join", "join"]);
    expect(editor.outbox.unanswered()).toHaveLength(1);
  } finally {
    resume.resolve();
    encoding.mockRestore();
  }
});

test("a sent edit is not replayed when the replacement host cannot confirm it", async () => {
  const { editor, client, pipe: first } = await open();
  editor.outbox.add({ kind: "possibly applied" });
  await client.pull();
  expect(first.sent.map((message) => message.type)).toEqual(["join", "change"]);
  client.detach();
  const again = attach(client);
  await again.deliver(joined(1, null, 8));
  expect(again.sent.map((message) => message.type)).toEqual(["join"]);
  expect(editor.dropped).toBe(true);
});

test("a late snapshot from a detached document cannot acknowledge a pending edit", async () => {
  const { editor, client, pipe: first } = await open();
  editor.outbox.add({ kind: "unanswered" });
  await client.pull();
  const late = first.deliver(joined(1, 1));
  client.detach();
  const again = attach(client);
  await late;
  await again.deliver(joined(0, 0, 8));
  expect(kindsOf(again)).toEqual(["join", "unanswered"]);
});

test("a reconnect that changes access reloads the editor before sending queued edits", async () => {
  const { editor, client } = await open(1);
  editor.outbox.add({ kind: "still mine" });
  for (const canEdit of [false, true]) {
    const pipe = new TestPipe();
    client.attach(pipe);
    const snapshot = joined(1, 0, 7, canEdit);
    await pipe.deliver({ ...snapshot, catchup: { kind: "missed", changes: [] } });
    expect(pipe.sent[1]).toMatchObject({ type: "join", epoch: 0 });
    await pipe.deliver(snapshot);
    await client.pull();
    expect(pipe.sent.filter((item) => item.type === "change").length).toBe(canEdit ? 1 : 0);
  }
});

test("a workbook setting can request a snapshot even on a read-only reconnect", async () => {
  class Workbook extends OutboxEditor {
    needsSnapshot = false;

    override apply(): void {
      this.needsSnapshot = true;
    }
  }
  const editor = new Workbook();
  const client = new Client();
  client.use(editor);
  const pipe = attach(client);
  await pipe.deliver(joined(0, 0, 7, false));
  const next = attach(client);
  await next.deliver({
    ...joined(1, 0, 7, false),
    catchup: {
      kind: "missed",
      changes: [{ client: "file", author: "File", rev: 1, seq: 0, body: { kind: "dateSystem" } }],
    },
  });
  expect(next.sent.at(-1)).toMatchObject({ type: "join", epoch: 0 });
});

test("an unsent edit waits through a read-only recovery view", async () => {
  const { editor, client } = await open();
  editor.outbox.add({ kind: "still mine" });
  const recovery = attach(client);
  await recovery.deliver({ ...joined(0, null, 8, false), recovery: true });
  await client.pull();
  expect(recovery.sent.map((message) => message.type)).toEqual(["join"]);
  const editable = attach(client);
  await editable.deliver(joined(1, null, 9));
  expect(kindsOf(editable)).toEqual(["join", "still mine"]);
});

test("a replaced PDF cannot return through a late asset or reconnection", async () => {
  const client = new Client();
  const pipe = new TestPipe();
  const hash = "b7".repeat(32);
  client.attach(pipe);
  const old = client.asset(hash);
  const second = client.asset(hash);
  expect(pipe.requested).toHaveLength(1);
  client.retainAssets(new Set());
  await expect(old).rejects.toMatchObject({ name: "AbortError" });
  await expect(second).rejects.toMatchObject({ name: "AbortError" });
  await pipe.deliverAsset(hash, [1]);
  expect(client.heldAsset(hash)).toBeUndefined();
  const next = attach(client);
  expect(next.requested).toEqual([]);
  const fresh = client.asset(hash);
  await next.deliverAsset(hash, [2]);
  expect(await fresh).toEqual(new Uint8Array([2]));
  client.retainAssets(new Set());
  expect(client.heldAsset(hash)).toBeUndefined();
});

test("a closed document cannot send more edits and reopens with a fresh snapshot", async () => {
  const { editor, client, pipe } = await open(6);
  await pipe.deliver({ type: "closed", reason: "removed" });
  editor.outbox.add({ kind: "late" });
  await client.pull();
  expect(pipe.sent.map((message) => message.type)).toEqual(["join"]);
  const next = new TestPipe();
  await client.attach(next);
  expect(next.sent[0]).toMatchObject({ type: "join", epoch: 0, rev: 0 });
});

test("reconnecting after a behind refusal keeps the unconfirmed batch", async () => {
  const { editor, client, pipe: first } = await open();
  editor.outbox.add({ kind: "confirmed" });
  await client.pull();
  const firstChange = first.sent[1] as Extract<ToDocument, { type: "change" }>;
  expect(firstChange.seq).toBe(1);
  const clientId = (first.sent[0] as Extract<ToDocument, { type: "join" }>).client;
  await first.deliver({
    type: "changed",
    rev: 1,
    author: "Ana",
    client: clientId,
    seq: 1,
    body: { kind: "confirmed" },
  });

  editor.outbox.add({ kind: "retried" });
  await client.pull();
  expect((first.sent[2] as Extract<ToDocument, { type: "change" }>).seq).toBe(2);
  await first.deliver({ type: "refused", seq: 2, reason: "behind" });
  expect((first.sent[3] as Extract<ToDocument, { type: "change" }>).seq).toBe(2);

  client.detach();
  const next = attach(client);
  await next.deliver(joined(2, 1, 8));
  expect(editor.dropped).toBe(false);
  expect(kindsOf(next)).toEqual(["join", "retried"]);
});
