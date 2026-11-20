import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DataLink } from "./client";

/** Stands in for the browser's WebSocket, and lets a test play the server. */
class FakeSocket {
  static readonly OPEN = 1;
  static last: FakeSocket;

  readyState = 0;
  binaryType = "";
  sent: Record<string, unknown>[] = [];
  onopen: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onclose: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;

  constructor(readonly url: string) {
    FakeSocket.last = this;
  }

  send(text: string): void {
    this.sent.push(JSON.parse(text));
  }

  close(): void {
    this.readyState = 3;
    this.onclose?.();
  }

  open(): void {
    this.readyState = FakeSocket.OPEN;
    this.onopen?.();
  }

  reply(data: unknown): void {
    this.onmessage?.({ data });
  }
}

async function connected() {
  const connecting = DataLink.connect({ url: "ws://engine", token: "secret" });
  const socket = FakeSocket.last;
  socket.open();
  return { link: await connecting, socket };
}

beforeEach(() => {
  vi.stubGlobal("WebSocket", FakeSocket);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

/** Segments the data link's own encoder wrote, answering request 7; see `segments.rs`. */
function segmentsMessage(): ArrayBuffer {
  const file = readFileSync(
    new URL(
      "../../../../../crates/datalink/fixtures/segments.bin",
      import.meta.url,
    ),
  );
  return file.buffer.slice(file.byteOffset, file.byteOffset + file.byteLength);
}

/** Asks six times, so the seventh request is the fixture's. */
async function seventh(ask: (link: DataLink) => Promise<unknown>) {
  const { link, socket } = await connected();
  for (let i = 0; i < 6; i++) void link.clouds().catch(() => {});
  return { link, socket, asked: ask(link) };
}

describe("DataLink.segments", () => {
  it("asks a service for what it finds now, in no more points than the view can show", async () => {
    const { link, socket } = await connected();
    void link.segments("cam1", "segmenter", 240000);

    expect(socket.sent).toEqual([
      {
        type: "segments",
        id: 1,
        camera: "cam1",
        service: "segmenter",
        points: 240000,
      },
    ]);
  });

  it("asks for a moment past with no service, its time as a string", async () => {
    const { link, socket } = await connected();
    void link.segments("cam1", null, 10, 1763000000123456789n);

    expect(socket.sent[0]).toEqual({
      type: "segments",
      id: 1,
      camera: "cam1",
      points: 10,
      at_ns: "1763000000123456789",
    });
  });

  it("gives back the segments answering it, told apart from a cloud", async () => {
    const { asked, socket } = await seventh((link) =>
      link.segments("cam1", "segmenter", 10),
    );

    socket.reply(segmentsMessage());
    const found = (await asked) as Awaited<ReturnType<DataLink["segments"]>>;

    expect([found.service, found.objects.map((o) => o.label)]).toEqual([
      "segmenter",
      ["crate", ""],
    ]);
  });

  it("counts as waiting until the segments arrive", async () => {
    const { link } = await connected();
    void link.segments("cam1", "segmenter", 10);

    expect(link.waiting).toBe(1);
  });

  it("fails when the service could not answer", async () => {
    const { link, socket } = await connected();
    const asking = link.segments("cam1", "fake", 10);

    socket.reply(
      JSON.stringify({
        type: "error",
        id: 1,
        message: "vision model does not implement a 3D segmenter",
      }),
    );

    await expect(asking).rejects.toThrow("3D segmenter");
  });
});

describe("DataLink.segmenters", () => {
  it("reads each camera with the services that segment it", async () => {
    const { link, socket } = await connected();
    const listing = link.segmenters();
    const sent = socket.sent[0];
    const cameras = [{ camera: "cam1", services: ["segmenter"] }];
    socket.reply(JSON.stringify({ type: "segmenters", id: sent.id, cameras }));

    expect([sent.type, await listing]).toEqual(["segmenters", cameras]);
  });
});
