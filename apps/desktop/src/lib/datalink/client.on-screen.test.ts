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

/** Lets the microtask that tells the engine run. */
const settled = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

describe("DataLink.showCamera", () => {
  it("tells the engine which cameras are on screen", async () => {
    const { link, socket } = await connected();

    link.showCamera("cam2");
    link.showCamera("cam1");
    await settled();

    expect(socket.sent).toEqual([
      { type: "on_screen", id: 1, cameras: ["cam1", "cam2"] },
    ]);
  });

  it("keeps a camera on screen while any panel still shows it", async () => {
    const { link, socket } = await connected();
    const first = link.showCamera("cam1");
    link.showCamera("cam1");
    await settled();

    first();
    await settled();

    expect(socket.sent).toHaveLength(1);
  });

  it("says when the last panel showing a camera closes", async () => {
    const { link, socket } = await connected();
    const release = link.showCamera("cam1");
    await settled();

    release();
    release();
    await settled();

    expect(socket.sent.at(-1)).toEqual({
      type: "on_screen",
      id: 2,
      cameras: [],
    });
    expect(socket.sent).toHaveLength(2);
  });

  it("does not tell the engine when a panel is closed and opened in one go", async () => {
    const { link, socket } = await connected();
    const release = link.showCamera("cam1");
    await settled();

    release();
    link.showCamera("cam1");
    await settled();

    expect(socket.sent).toHaveLength(1);
  });

  it("settles the engine's answer", async () => {
    const { link, socket } = await connected();
    link.showCamera("cam1");
    await settled();

    socket.reply(JSON.stringify({ type: "on_screen", id: 1 }));

    expect(link.waiting).toBe(0);
  });
});
