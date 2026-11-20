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

/** A cloud message as the data link encodes it, with one point and no colour. */
function cloudMessage(id: number) {
  const buffer = new ArrayBuffer(32 + 12);
  const view = new DataView(buffer);
  view.setUint32(0, 0x314c4344, true);
  view.setUint32(4, id, true);
  view.setBigInt64(8, 5n, true);
  view.setUint32(16, 1, true);
  view.setUint32(20, 1, true);
  view.setFloat32(32, 0.25, true);
  return buffer;
}

const LISTENING = { state: "on", port: 3030 } as const;

describe("DataLink.drawings", () => {
  it("asks for what changed since the revision last seen", async () => {
    const { link, socket } = await connected();
    void link.drawings(41);

    expect(socket.sent).toEqual([{ type: "drawings", id: 1, since: 41 }]);
  });

  it("gives back what is drawn and whether programs can draw here", async () => {
    const { link, socket } = await connected();
    const asked = link.drawings();
    socket.reply(
      JSON.stringify({
        type: "drawings",
        id: 1,
        revision: 42,
        listening: LISTENING,
        count: 0,
        entities: [],
      }),
    );

    await expect(asked).resolves.toEqual({
      revision: 42,
      listening: LISTENING,
      count: 0,
      entities: [],
      clearedNs: null,
    });
  });

  it("asks a recording for what was drawn at a moment, exactly", async () => {
    const { link, socket } = await connected();
    void link.drawings(3, 1763000000123456789n);

    expect(socket.sent).toEqual([
      { type: "drawings", id: 1, since: 3, at_ns: "1763000000123456789" },
    ]);
  });

  it("gives back when a recording's drawings were last cleared, exactly", async () => {
    const { link, socket } = await connected();
    const asked = link.drawings(undefined, 5n);
    socket.reply(
      JSON.stringify({
        type: "drawings",
        id: 1,
        revision: 4,
        listening: LISTENING,
        count: 0,
        entities: [],
        cleared_ns: "1763000000123456789",
      }),
    );

    expect((await asked).clearedNs).toBe(1763000000123456789n);
  });

  it("gives back no entities when nothing changed", async () => {
    const { link, socket } = await connected();
    const asked = link.drawings(42);
    socket.reply(
      JSON.stringify({
        type: "drawings",
        id: 1,
        revision: 42,
        listening: LISTENING,
        count: 3,
        entities: null,
      }),
    );

    expect((await asked).entities).toBeNull();
  });
});

describe("DataLink.drawnPoints", () => {
  it("asks for a drawn thing's points, no more than the view can show", async () => {
    const { link, socket } = await connected();
    void link.drawnPoints("ab12", 5000);

    expect(socket.sent).toEqual([
      { type: "drawn_points", id: 1, uuid: "ab12", points: 5000 },
    ]);
  });

  it("gives back the points as a cloud", async () => {
    const { link, socket } = await connected();
    const asked = link.drawnPoints("ab12", 5000);
    socket.reply(cloudMessage(1));

    const cloud = await asked;
    expect([cloud.count, cloud.positions[0], cloud.colours]).toEqual([
      1,
      0.25,
      null,
    ]);
  });

  it("fails when nothing drawn has that id", async () => {
    const { link, socket } = await connected();
    const asked = link.drawnPoints("gone", 10);
    socket.reply(
      JSON.stringify({ type: "error", id: 1, message: "nothing drawn" }),
    );

    await expect(asked).rejects.toThrow("nothing drawn");
  });
});

describe("DataLink.drawnPoints in a recording", () => {
  it("asks for the points a thing had at a moment", async () => {
    const { link, socket } = await connected();
    void link.drawnPoints("ab12", 5000, 1763000000123456789n);

    expect(socket.sent).toEqual([
      {
        type: "drawn_points",
        id: 1,
        uuid: "ab12",
        points: 5000,
        at_ns: "1763000000123456789",
      },
    ]);
  });
});

describe("DataLink.recordedPlans", () => {
  it("gives back each plan with who asked and what became of its runs", async () => {
    const { link, socket } = await connected();
    const asked = link.recordedPlans();
    expect(socket.sent).toEqual([{ type: "recorded_plans", id: 1 }]);
    socket.reply(
      JSON.stringify({
        type: "recorded_plans",
        id: 1,
        plans: [
          {
            plan: {
              plan: 4,
              component: "arm1",
              goal: {
                frame: "world",
                pose: { x: 1, y: 2, z: 3, o_x: 0, o_y: 0, o_z: 1, theta: 0 },
              },
              steps: [[0], [1]],
              units: ["deg"],
              travel: [1],
              path_mm: 5,
              touching: [],
              unchecked: [],
              unplanned: [],
              planned_ms: 9,
              t_ns: "1763000000000000001",
              by: "Codex",
            },
            recorded_ns: "1763000000000000001",
            runs: [
              {
                t_ns: "1763000000000000002",
                plan: 4,
                by: "Codex",
                state: "refused",
                reason: "arm1 has moved",
              },
            ],
          },
        ],
      }),
    );

    const [plan] = await asked;
    expect([plan.plan.by, plan.recordedNs, plan.runs[0]]).toEqual([
      "Codex",
      1763000000000000001n,
      {
        tNs: 1763000000000000002n,
        by: "Codex",
        state: "refused",
        reason: "arm1 has moved",
      },
    ]);
  });
});

describe("DataLink.clearDrawings", () => {
  it("takes everything away and says how much", async () => {
    const { link, socket } = await connected();
    const cleared = link.clearDrawings();
    expect(socket.sent).toEqual([{ type: "clear_drawings", id: 1 }]);
    socket.reply(
      JSON.stringify({ type: "drawings_cleared", id: 1, removed: 3 }),
    );

    await expect(cleared).resolves.toBe(3);
  });
});
