import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DataLink } from "./client";
import { buildFrame } from "./frame.testing";

/** Stands in for the browser's WebSocket, and lets a test play the server. */
class FakeSocket {
  static readonly OPEN = 1;
  static last: FakeSocket;

  readyState = 0;
  binaryType = "";
  sent: Record<string, unknown>[] = [];
  closed = false;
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
    this.closed = true;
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

describe("DataLink.connect", () => {
  it("puts the token in the address, escaped", async () => {
    const connecting = DataLink.connect({ url: "ws://engine", token: "a b&c" });
    FakeSocket.last.open();
    await connecting;

    expect(FakeSocket.last.url).toBe("ws://engine/?token=a%20b%26c");
  });

  it("asks for binary messages as array buffers", async () => {
    const { socket } = await connected();

    expect(socket.binaryType).toBe("arraybuffer");
  });

  it("fails with the address when the socket cannot connect", async () => {
    const connecting = DataLink.connect({ url: "ws://engine", token: "t" });
    FakeSocket.last.onerror?.();

    await expect(connecting).rejects.toThrow(
      "could not connect to the engine at ws://engine",
    );
  });
});

describe("DataLink.connect, when the caller gives up", () => {
  it("opens no socket if the caller had already given up", async () => {
    const before = FakeSocket.last;
    const abort = new AbortController();
    abort.abort();

    const connecting = DataLink.connect(
      { url: "ws://engine", token: "t" },
      abort.signal,
    );

    await expect(connecting).rejects.toThrow("connection abandoned");
    expect(FakeSocket.last).toBe(before);
  });

  it("closes the socket if the caller gives up while it is still connecting", async () => {
    const abort = new AbortController();
    const connecting = DataLink.connect(
      { url: "ws://engine", token: "t" },
      abort.signal,
    );
    connecting.catch(() => {});

    abort.abort();

    expect(FakeSocket.last.closed).toBe(true);
  });

  it("fails the connection attempt if the caller gives up while it is still connecting", async () => {
    const abort = new AbortController();
    const connecting = DataLink.connect(
      { url: "ws://engine", token: "t" },
      abort.signal,
    );

    abort.abort();

    await expect(connecting).rejects.toThrow("connection abandoned");
  });

  it("closes the socket if it opens after the caller gave up", async () => {
    const abort = new AbortController();
    const connecting = DataLink.connect(
      { url: "ws://engine", token: "t" },
      abort.signal,
    );
    connecting.catch(() => {});
    const socket = FakeSocket.last;
    abort.abort();
    socket.closed = false;

    socket.open();

    expect(socket.closed).toBe(true);
  });

  it("closes the link if the caller gives up after it has connected", async () => {
    const abort = new AbortController();
    const connecting = DataLink.connect(
      { url: "ws://engine", token: "t" },
      abort.signal,
    );
    const socket = FakeSocket.last;
    socket.open();
    await connecting;

    abort.abort();

    expect(socket.closed).toBe(true);
  });
});

describe("DataLink.catalog", () => {
  it("sends a catalog request", async () => {
    const { link, socket } = await connected();

    void link.catalog();

    expect(socket.sent).toEqual([{ type: "catalog" }]);
  });

  it("returns the signals and reads the newest time as a bigint", async () => {
    const { link, socket } = await connected();
    const catalog = link.catalog();

    socket.reply(
      JSON.stringify({
        type: "catalog",
        signals: [{ id: 0, name: "motor/current", unit: "A" }],
        latest_ns: "1763000000123456789",
      }),
    );

    await expect(catalog).resolves.toEqual({
      signals: [{ id: 0, name: "motor/current", unit: "A" }],
      latestNs: BigInt("1763000000123456789"),
    });
  });

  it("reports no newest time when the engine has no data", async () => {
    const { link, socket } = await connected();
    const catalog = link.catalog();

    socket.reply(
      JSON.stringify({ type: "catalog", signals: [], latest_ns: null }),
    );

    expect((await catalog).latestNs).toBeNull();
  });

  it("fails when the engine answers with an error that names no request", async () => {
    const { link, socket } = await connected();
    const catalog = link.catalog();

    socket.reply(
      JSON.stringify({ type: "error", id: null, message: "malformed request" }),
    );

    await expect(catalog).rejects.toThrow("malformed request");
  });
});

describe("DataLink.frame", () => {
  it("asks for the newest data when no end time is given", async () => {
    const { link, socket } = await connected();

    void link.frame({ signals: [0, 2], spanNs: 10e9, buckets: 800 });

    expect(socket.sent).toEqual([
      { type: "frame", id: 1, signals: [0, 2], span_ns: 10e9, buckets: 800 },
    ]);
  });

  it("sends an end time as a string, digit for digit", async () => {
    const { link, socket } = await connected();

    void link.frame({
      signals: [0],
      spanNs: 1e9,
      buckets: 10,
      t1Ns: BigInt("1763000000123456789"),
    });

    expect(socket.sent[0].t1_ns).toBe("1763000000123456789");
  });

  it("gives each reply to the request it answers, whatever order they arrive in", async () => {
    const { link, socket } = await connected();
    const first = link.frame({ signals: [0], spanNs: 1e9, buckets: 1 });
    const second = link.frame({ signals: [0], spanNs: 1e9, buckets: 2 });

    socket.reply(buildFrame({ requestId: 2, buckets: 2, series: [] }));
    socket.reply(buildFrame({ requestId: 1, buckets: 1, series: [] }));

    expect([(await first).buckets, (await second).buckets]).toEqual([1, 2]);
  });

  it("fails only the request an error names", async () => {
    const { link, socket } = await connected();
    const bad = link.frame({ signals: [99], spanNs: 1e9, buckets: 1 });
    const good = link.frame({ signals: [0], spanNs: 1e9, buckets: 1 });

    socket.reply(
      JSON.stringify({ type: "error", id: 1, message: "unknown signal" }),
    );
    socket.reply(buildFrame({ requestId: 2, series: [] }));

    await expect(bad).rejects.toThrow("unknown signal");
    await expect(good).resolves.toMatchObject({ requestId: 2 });
  });

  it("fails straight away when the socket is not open", async () => {
    const { link, socket } = await connected();
    socket.readyState = 3;

    await expect(
      link.frame({ signals: [0], spanNs: 1e9, buckets: 1 }),
    ).rejects.toThrow("data link is not open");
  });

  it("ignores a reply nobody is waiting for", async () => {
    const { link, socket } = await connected();
    socket.reply(buildFrame({ requestId: 41, series: [] }));
    const frame = link.frame({ signals: [0], spanNs: 1e9, buckets: 1 });

    socket.reply(buildFrame({ requestId: 1, series: [] }));

    await expect(frame).resolves.toMatchObject({ requestId: 1 });
  });
});

describe("DataLink.read", () => {
  const reading = (id: number, readings: unknown[]) =>
    JSON.stringify({ type: "reading", id, readings });

  it("sends both times as strings, digit for digit", async () => {
    const { link, socket } = await connected();

    void link.read({
      signals: [3],
      t0Ns: BigInt("1763000000123456789"),
      t1Ns: BigInt("1763000000123456790"),
    });

    expect(socket.sent).toEqual([
      {
        type: "read",
        id: 1,
        signals: [3],
        t0_ns: "1763000000123456789",
        t1_ns: "1763000000123456790",
      },
    ]);
  });

  it("reads sample times as bigints and keeps values exactly as sent", async () => {
    const { link, socket } = await connected();
    const read = link.read({ signals: [3], t0Ns: 0n, t1Ns: 1n });

    socket.reply(
      reading(1, [
        {
          signal: 3,
          at_start: { t_ns: "1763000000123456789", value: 1.000000123456789 },
          at_end: { t_ns: "1763000000123456790", value: -2 },
          summary: { count: 2, min: -2, max: 1.000000123456789, mean: 0.5 },
        },
      ]),
    );

    expect(await read).toEqual([
      {
        signalId: 3,
        atStart: {
          tNs: BigInt("1763000000123456789"),
          value: 1.000000123456789,
        },
        atEnd: { tNs: BigInt("1763000000123456790"), value: -2 },
        summary: { count: 2, min: -2, max: 1.000000123456789, mean: 0.5 },
      },
    ]);
  });

  it("reads a gap's missing value as not a number", async () => {
    const { link, socket } = await connected();
    const read = link.read({ signals: [0], t0Ns: 0n, t1Ns: 1n });

    socket.reply(
      reading(1, [
        {
          signal: 0,
          at_start: null,
          at_end: { t_ns: "5", value: null },
          summary: null,
        },
      ]),
    );

    const [only] = await read;
    expect([only.atStart, only.atEnd?.value, only.summary]).toEqual([
      null,
      Number.NaN,
      null,
    ]);
  });

  it("never mistakes a reading for a frame with the same place in the queue", async () => {
    const { link, socket } = await connected();
    const frame = link.frame({ signals: [0], spanNs: 1e9, buckets: 1 });
    const read = link.read({ signals: [0], t0Ns: 0n, t1Ns: 1n });

    socket.reply(reading(2, []));
    socket.reply(buildFrame({ requestId: 1, series: [] }));

    await expect(read).resolves.toEqual([]);
    await expect(frame).resolves.toMatchObject({ requestId: 1 });
  });

  it("fails only the request an error names", async () => {
    const { link, socket } = await connected();
    const bad = link.read({ signals: [99], t0Ns: 0n, t1Ns: 1n });
    const good = link.read({ signals: [0], t0Ns: 0n, t1Ns: 1n });

    socket.reply(
      JSON.stringify({ type: "error", id: 1, message: "unknown signal" }),
    );
    socket.reply(reading(2, []));

    await expect(bad).rejects.toThrow("unknown signal");
    await expect(good).resolves.toEqual([]);
  });

  it("fails when the socket closes", async () => {
    const { link, socket } = await connected();
    const read = link.read({ signals: [0], t0Ns: 0n, t1Ns: 1n });

    socket.close();

    await expect(read).rejects.toThrow("data link closed");
  });

  it("fails straight away when the socket is not open", async () => {
    const { link, socket } = await connected();
    socket.readyState = 3;

    await expect(
      link.read({ signals: [0], t0Ns: 0n, t1Ns: 1n }),
    ).rejects.toThrow("data link is not open");
  });
});

describe("DataLink.profile", () => {
  const tree = {
    name: "all",
    self: 0,
    children: [{ name: "server", self: 3, children: [] }],
  };

  it("sends both times as strings, digit for digit", async () => {
    const { link, socket } = await connected();

    void link.profile({
      t0Ns: BigInt("1763000000123456789"),
      t1Ns: BigInt("1763000000123456790"),
    });

    expect(socket.sent).toEqual([
      {
        type: "profile",
        id: 1,
        t0_ns: "1763000000123456789",
        t1_ns: "1763000000123456790",
      },
    ]);
  });

  it("gives back the call tree", async () => {
    const { link, socket } = await connected();
    const profile = link.profile({ t0Ns: 0n, t1Ns: 1n });

    socket.reply(JSON.stringify({ type: "profile", id: 1, root: tree }));

    await expect(profile).resolves.toEqual(tree);
  });

  it("fails only the request an error names", async () => {
    const { link, socket } = await connected();
    const bad = link.profile({ t0Ns: 0n, t1Ns: 1n });
    const good = link.profile({ t0Ns: 0n, t1Ns: 1n });

    socket.reply(JSON.stringify({ type: "error", id: 1, message: "no" }));
    socket.reply(JSON.stringify({ type: "profile", id: 2, root: tree }));

    await expect(bad).rejects.toThrow("no");
    await expect(good).resolves.toEqual(tree);
  });

  it("fails when the socket closes", async () => {
    const { link, socket } = await connected();
    const profile = link.profile({ t0Ns: 0n, t1Ns: 1n });

    socket.close();

    await expect(profile).rejects.toThrow("data link closed");
  });

  it("is counted while it waits for its answer", async () => {
    const { link, socket } = await connected();
    const profile = link.profile({ t0Ns: 0n, t1Ns: 1n });
    const waiting = link.waiting;

    socket.reply(JSON.stringify({ type: "profile", id: 1, root: tree }));
    await profile;

    expect([waiting, link.waiting]).toEqual([1, 0]);
  });
});

describe("DataLink, machine requests", () => {
  const wire = {
    state: "connected",
    address: "bench:8080",
    problem: null,
    session: true,
    key_id: "key-1",
    key_problem: null,
    resources: [
      {
        api: "rdk:component:motor",
        name: "left",
        plotted: true,
        problem: null,
      },
    ],
  };
  const { key_id: keyId, key_problem: keyProblem, ...rest } = wire;
  const status = { ...rest, keyId, keyProblem };

  it("says when the machine refused the key", async () => {
    const { link, socket } = await connected();
    const asking = link.machine();

    socket.reply(
      JSON.stringify({
        type: "machine",
        id: 1,
        ...wire,
        state: "connecting",
        key_problem: "refused",
      }),
    );

    await expect(asking).resolves.toMatchObject({ keyProblem: "refused" });
  });

  it("sends the address to connect to", async () => {
    const { link, socket } = await connected();

    void link.connectMachine("bench:8080");

    expect(socket.sent).toEqual([
      { type: "connect", address: "bench:8080", id: 1 },
    ]);
  });

  it("gives back the machine's status in reply to connect", async () => {
    const { link, socket } = await connected();
    const connecting = link.connectMachine("bench:8080");

    socket.reply(JSON.stringify({ type: "machine", id: 1, ...wire }));

    await expect(connecting).resolves.toEqual(status);
  });

  it("sends an API key's id and secret with the address", async () => {
    const { link, socket } = await connected();

    void link.connectMachine("bench:8080", { id: "key-1", key: "s3cret" });

    expect(socket.sent).toEqual([
      {
        type: "connect",
        address: "bench:8080",
        key_id: "key-1",
        key: "s3cret",
        id: 1,
      },
    ]);
  });

  it("asks to disconnect", async () => {
    const { link, socket } = await connected();

    void link.disconnectMachine();

    expect(socket.sent).toEqual([{ type: "disconnect", id: 1 }]);
  });

  it("asks for the machine's status", async () => {
    const { link, socket } = await connected();
    const asking = link.machine();

    socket.reply(JSON.stringify({ type: "machine", id: 1, ...wire }));

    expect(socket.sent).toEqual([{ type: "machine", id: 1 }]);
    await expect(asking).resolves.toEqual(status);
  });

  it("asks to stop, and finishes when the engine says it stopped", async () => {
    const { link, socket } = await connected();
    const stopping = link.stop();

    socket.reply(JSON.stringify({ type: "stopped", id: 1 }));

    expect(socket.sent).toEqual([{ type: "stop", id: 1 }]);
    await expect(stopping).resolves.toBeUndefined();
  });

  it("fails a stop the engine could not carry out", async () => {
    const { link, socket } = await connected();
    const stopping = link.stop();

    socket.reply(
      JSON.stringify({
        type: "error",
        id: 1,
        message: "not connected to a machine",
      }),
    );

    await expect(stopping).rejects.toThrow("not connected to a machine");
  });

  it("fails a connect request the engine refused", async () => {
    const { link, socket } = await connected();
    const connecting = link.connectMachine(" ");

    socket.reply(JSON.stringify({ type: "error", id: 1, message: "no" }));

    await expect(connecting).rejects.toThrow("no");
  });

  it("fails machine requests when the socket closes", async () => {
    const { link, socket } = await connected();
    const asking = link.machine();
    const stopping = link.stop();

    socket.close();

    await expect(asking).rejects.toThrow("data link closed");
    await expect(stopping).rejects.toThrow("data link closed");
  });

  it("counts machine requests while they wait", async () => {
    const { link, socket } = await connected();
    const asking = link.machine();
    const stopping = link.stop();
    const waiting = link.waiting;

    socket.reply(JSON.stringify({ type: "machine", id: 1, ...wire }));
    socket.reply(JSON.stringify({ type: "stopped", id: 2 }));
    await Promise.all([asking, stopping]);

    expect([waiting, link.waiting]).toEqual([2, 0]);
  });
});

describe("DataLink.waiting", () => {
  it("counts the requests that have not been answered yet", async () => {
    const { link } = await connected();

    void link.frame({ signals: [0], spanNs: 1e9, buckets: 1 });
    void link.catalog();
    void link.read({ signals: [0], t0Ns: 0n, t1Ns: 1n });

    expect(link.waiting).toBe(3);
  });

  it("forgets a read once it has been answered", async () => {
    const { link, socket } = await connected();
    const read = link.read({ signals: [0], t0Ns: 0n, t1Ns: 1n });

    socket.reply(JSON.stringify({ type: "reading", id: 1, readings: [] }));
    await read;

    expect(link.waiting).toBe(0);
  });

  it("forgets a read once it has failed", async () => {
    const { link, socket } = await connected();
    const read = link.read({ signals: [0], t0Ns: 0n, t1Ns: 1n });

    socket.reply(JSON.stringify({ type: "error", id: 1, message: "no" }));
    await read.catch(() => {});

    expect(link.waiting).toBe(0);
  });

  it("forgets a frame request once it has been answered", async () => {
    const { link, socket } = await connected();
    const frame = link.frame({ signals: [0], spanNs: 1e9, buckets: 1 });

    socket.reply(buildFrame({ requestId: 1, series: [] }));
    await frame;

    expect(link.waiting).toBe(0);
  });

  it("forgets a frame request once it has failed", async () => {
    const { link, socket } = await connected();
    const frame = link.frame({ signals: [0], spanNs: 1e9, buckets: 1 });

    socket.reply(JSON.stringify({ type: "error", id: 1, message: "no" }));
    await frame.catch(() => {});

    expect(link.waiting).toBe(0);
  });

  it("forgets a request that could not be sent", async () => {
    const { link, socket } = await connected();
    socket.readyState = 3;

    await link.frame({ signals: [0], spanNs: 1e9, buckets: 1 }).catch(() => {});

    expect(link.waiting).toBe(0);
  });

  it("forgets a catalog request that could not be sent", async () => {
    const { link, socket } = await connected();
    socket.readyState = 3;

    await link.catalog().catch(() => {});

    expect(link.waiting).toBe(0);
  });

  it("forgets everything when the socket closes", async () => {
    const { link, socket } = await connected();
    link.frame({ signals: [0], spanNs: 1e9, buckets: 1 }).catch(() => {});
    link.catalog().catch(() => {});

    socket.close();

    expect(link.waiting).toBe(0);
  });
});

describe("DataLink, when something goes wrong", () => {
  it("fails everything waiting when the socket closes", async () => {
    const { link, socket } = await connected();
    const frame = link.frame({ signals: [0], spanNs: 1e9, buckets: 1 });
    const catalog = link.catalog();

    socket.close();

    await expect(frame).rejects.toThrow("data link closed");
    await expect(catalog).rejects.toThrow("data link closed");
  });

  it("fails everything waiting when a frame cannot be decoded", async () => {
    const { link, socket } = await connected();
    const frame = link.frame({ signals: [0], spanNs: 1e9, buckets: 1 });

    socket.reply(new ArrayBuffer(8));

    await expect(frame).rejects.toThrow(/too short/);
  });

  it("closes the socket when a frame cannot be decoded", async () => {
    const { link, socket } = await connected();
    const frame = link.frame({ signals: [0], spanNs: 1e9, buckets: 1 });
    frame.catch(() => {});

    socket.reply(new ArrayBuffer(8));

    expect(socket.closed).toBe(true);
  });

  it("closes the socket when asked to", async () => {
    const { link, socket } = await connected();

    link.close();

    expect(socket.closed).toBe(true);
  });
});
