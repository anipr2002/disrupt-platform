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

/** A cloud message as the data link encodes it, with one point; see `cloud.rs`. */
function cloudMessage(id: number) {
  const buffer = new ArrayBuffer(32 + 12 + 3);
  const view = new DataView(buffer);
  view.setUint32(0, 0x314c4344, true);
  view.setUint32(4, id, true);
  view.setBigInt64(8, 5n, true);
  view.setUint32(16, 1, true);
  view.setUint32(20, 921600, true);
  view.setFloat32(24, 0.005, true);
  view.setUint32(28, 1, true);
  view.setFloat32(32, 1.5, true);
  new Uint8Array(buffer, 44).set([255, 0, 9]);
  return buffer;
}

describe("DataLink.cloud", () => {
  it("asks for no more points than the view can show", async () => {
    const { link, socket } = await connected();
    void link.cloud("cam1", 240000);

    expect(socket.sent).toEqual([
      { type: "cloud", id: 1, component: "cam1", points: 240000 },
    ]);
  });

  it("sends the time asked for as a string, digit for digit", async () => {
    const { link, socket } = await connected();
    void link.cloud("cam1", 10, 1763000000123456789n);

    expect(socket.sent[0].at_ns).toBe("1763000000123456789");
  });

  it("gives back the cloud answering it, told apart from a frame or a picture", async () => {
    const { link, socket } = await connected();
    const looking = link.cloud("cam1", 10);

    socket.reply(cloudMessage(1));
    const cloud = await looking;

    expect([
      cloud.count,
      cloud.of,
      cloud.positions[0],
      [...(cloud.colours ?? [])],
    ]).toEqual([1, 921600, 1.5, [255, 0, 9]]);
  });

  it("counts as waiting until the cloud arrives", async () => {
    const { link } = await connected();
    void link.cloud("cam1", 10);

    expect(link.waiting).toBe(1);
  });

  it("fails when the camera could not answer", async () => {
    const { link, socket } = await connected();
    const looking = link.cloud("motor1", 10);

    socket.reply(
      JSON.stringify({
        type: "error",
        id: 1,
        message: "motor1 is a rdk:component:motor, which has no point cloud",
      }),
    );

    await expect(looking).rejects.toThrow("which has no point cloud");
  });

  it("fails when the link closes before the cloud arrives", async () => {
    const { link, socket } = await connected();
    const looking = link.cloud("cam1", 10);

    socket.close();

    await expect(looking).rejects.toThrow("data link closed");
  });
});

describe("DataLink.clouds", () => {
  it("reads the cameras there are point clouds of", async () => {
    const { link, socket } = await connected();
    const listing = link.clouds();
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({ type: "clouds", id: sent.id, cameras: ["cam1"] }),
    );

    expect([sent.type, await listing]).toEqual(["clouds", ["cam1"]]);
  });
});
