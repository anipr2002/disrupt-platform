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
    this.onmessage?.({ data: JSON.stringify(data) });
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

const STATUS = {
  type: "bridge",
  state: "connected",
  url: "ws://localhost:8765",
  problem: null,
  server: {
    name: "",
    protocol: "foxglove.sdk.v1",
    ros_distro: "jazzy",
    capabilities: ["services"],
  },
  since_ns: "1764400000000000001",
  topics: 7,
  problems: 1,
  plots: [{ path: "/p.x", signal: 4, problem: null }],
};

describe("DataLink's ROS bridge", () => {
  it("connects by address and reads how the bridge stands, times exactly", async () => {
    const { link, socket } = await connected();

    const asked = link.bridgeConnect("localhost");
    socket.reply({ ...STATUS, id: 1 });

    expect(socket.sent).toEqual([
      { type: "bridge_connect", url: "localhost", id: 1 },
    ]);
    expect(await asked).toEqual({
      state: "connected",
      url: "ws://localhost:8765",
      problem: null,
      server: {
        name: "",
        protocol: "foxglove.sdk.v1",
        rosDistro: "jazzy",
        capabilities: ["services"],
      },
      sinceNs: 1764400000000000001n,
      topics: 7,
      problems: 1,
      plots: [{ path: "/p.x", signal: 4, problem: null }],
    });
  });

  it("reads topics and problems", async () => {
    const { link, socket } = await connected();

    const topics = link.bridgeTopics();
    const problems = link.bridgeProblems();
    socket.reply({
      type: "bridge_topics",
      id: 1,
      topics: [
        {
          topic: "/fixture/pose",
          schema: "geometry_msgs/msg/PoseStamped",
          encoding: "cdr",
          schema_encoding: "ros2msg",
          problem: null,
          subscribed: true,
          rate_hz: 10.02,
          messages: 40,
        },
      ],
    });
    socket.reply({
      type: "bridge_problems",
      id: 2,
      problems: [
        {
          level: "warning",
          kind: "held_back",
          topic: null,
          message: "held back",
          count: 2,
          from_ns: "5",
          until_ns: "9",
        },
      ],
    });

    expect(await topics).toEqual([
      {
        topic: "/fixture/pose",
        schema: "geometry_msgs/msg/PoseStamped",
        encoding: "cdr",
        schemaEncoding: "ros2msg",
        problem: null,
        subscribed: true,
        rateHz: 10.02,
        messages: 40,
      },
    ]);
    expect(await problems).toEqual([
      {
        level: "warning",
        kind: "held_back",
        topic: null,
        message: "held back",
        count: 2,
        fromNs: 5n,
        untilNs: 9n,
      },
    ]);
  });

  it("says what it shows, and hears how each plotted path stands", async () => {
    const { link, socket } = await connected();

    const plots = link.bridgeWants({
      topics: ["/a"],
      paths: ["/a.x"],
      all: true,
    });
    socket.reply({
      type: "bridge_wants",
      id: 1,
      plots: [{ path: "/a.x", signal: null, problem: "no topic" }],
    });

    expect(socket.sent[0]).toEqual({
      type: "bridge_wants",
      topics: ["/a"],
      paths: ["/a.x"],
      all: true,
      id: 1,
    });
    expect(await plots).toEqual([
      { path: "/a.x", signal: null, problem: "no topic" },
    ]);
  });

  it("asks for a newer message than the one shown, with arrays opened", async () => {
    const { link, socket } = await connected();

    const first = link.bridgeLatest("/a", null, []);
    const newer = link.bridgeLatest("/a", 41n, [
      { path: ["data"], count: 110 },
    ]);
    socket.reply({
      type: "bridge_latest",
      id: 2,
      topic: "/a",
      seq: "42",
      log_time_ns: "100",
      received_ns: "200",
      bytes: 12,
      message: { t: "message", fields: [["x", { t: "int", v: "3" }]] },
      problem: null,
    });
    socket.reply({
      type: "bridge_latest",
      id: 1,
      topic: "/a",
      seq: null,
      log_time_ns: null,
      received_ns: null,
      bytes: null,
      message: null,
      problem: null,
    });

    expect(socket.sent).toEqual([
      { type: "bridge_latest", topic: "/a", id: 1 },
      {
        type: "bridge_latest",
        topic: "/a",
        after: "41",
        open: [{ path: ["data"], count: 110 }],
        id: 2,
      },
    ]);
    expect(await newer).toEqual({
      topic: "/a",
      seq: 42n,
      logTimeNs: 100n,
      receivedNs: 200n,
      bytes: 12,
      message: { t: "message", fields: [["x", { t: "int", v: "3" }]] },
      problem: null,
    });
    expect((await first).message).toBeNull();
  });

  it("checks a path being typed", async () => {
    const { link, socket } = await connected();

    const check = link.bridgePath("/a.");
    socket.reply({
      type: "bridge_path",
      id: 1,
      problem: { message: "a field goes here", start: 3, end: 4 },
      type_name: null,
      replace: [3, 3],
      suggestions: [{ text: "x", detail: "float64" }],
    });

    expect(await check).toEqual({
      problem: { message: "a field goes here", start: 3, end: 4 },
      typeName: null,
      replace: [3, 3],
      suggestions: [{ text: "x", detail: "float64" }],
    });
  });

  it("fails a request the engine refused, saying why", async () => {
    const { link, socket } = await connected();

    const asked = link.bridgeLatest("/a", null, []);
    socket.reply({ type: "error", id: 1, message: "no bridge is connected" });

    await expect(asked).rejects.toThrow("no bridge is connected");
  });

  it("disconnects, and fails what waits when the link closes", async () => {
    const { link, socket } = await connected();

    const gone = link.bridgeDisconnect();
    socket.reply({ ...STATUS, id: 1, state: "idle", url: null, server: null });
    const waiting = link.bridge();
    socket.close();

    expect((await gone).state).toBe("idle");
    expect(socket.sent[0]).toEqual({ type: "bridge_disconnect", id: 1 });
    await expect(waiting).rejects.toThrow("data link closed");
  });
});
