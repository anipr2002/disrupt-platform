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

  it("changes a configuration and gives it before and after", async () => {
    const { link, socket } = await connected();
    const changing = link.changeConfig(
      [{ kind: "remove", component: "crate1" }],
      { base: "{}", save: true },
    );

    socket.reply(
      JSON.stringify({
        type: "config_changed",
        id: 1,
        before: "{}",
        after: '{"components":[]}',
        saved: true,
      }),
    );

    expect(socket.sent[0]).toEqual({
      type: "change_config",
      id: 1,
      changes: [{ kind: "remove", component: "crate1" }],
      base: "{}",
      save: true,
    });
    await expect(changing).resolves.toEqual({
      before: "{}",
      after: '{"components":[]}',
      saved: true,
    });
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
    run: null,
    access: null,
    sampling: null,
    health: null,
    frames: { frames: 5, revision: 2 },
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

  it("reads how each part stands, with viam-server's times in milliseconds", async () => {
    const { link, socket } = await connected();
    const asking = link.machine();

    socket.reply(
      JSON.stringify({
        type: "machine",
        id: 1,
        ...wire,
        health: {
          starting: false,
          parts: [
            {
              api: "rdk:component:motor",
              name: "left",
              state: "unhealthy",
              error: "no encoder",
              since_ns: "1794929567815354000",
            },
          ],
          modules: [
            {
              name: "disrupt",
              state: "ready",
              error: null,
              failures: 0,
              restarts: 2,
              since_ns: null,
            },
          ],
        },
      }),
    );

    await expect(asking).resolves.toMatchObject({
      health: {
        starting: false,
        parts: [
          {
            api: "rdk:component:motor",
            name: "left",
            state: "unhealthy",
            error: "no encoder",
            sinceMs: 1794929567815,
          },
        ],
        modules: [{ name: "disrupt", restarts: 2, sinceMs: null }],
      },
    });
  });

  it("asks for the changes in a machine's health over a stretch of time", async () => {
    const { link, socket } = await connected();
    const asking = link.healthChanges({ t0Ns: 1n, t1Ns: 2n, limit: 50 });

    socket.reply(
      JSON.stringify({
        type: "health_changes",
        id: 1,
        changes: [
          {
            t_ns: "1794929567815354001",
            api: null,
            name: "disrupt",
            change: "restarted",
            error: null,
          },
        ],
        total: 3,
      }),
    );

    expect(socket.sent).toEqual([
      { type: "health_changes", id: 1, t0_ns: "1", t1_ns: "2", limit: 50 },
    ]);
    await expect(asking).resolves.toEqual({
      changes: [
        {
          tNs: 1794929567815354001n,
          api: null,
          name: "disrupt",
          change: "restarted",
          error: null,
        },
      ],
      total: 3,
    });
  });

  it("opens a shell and gives back its number", async () => {
    const { link, socket } = await connected();
    const opening = link.openShell("shell", 80, 24);

    socket.reply(JSON.stringify({ type: "shell_opened", id: 1, shell: 3 }));

    expect(socket.sent).toEqual([
      { type: "shell_open", id: 1, service: "shell", cols: 80, rows: 24 },
    ]);
    await expect(opening).resolves.toBe(3);
  });

  it("asks which models an agent offers, and starts on one", async () => {
    const { link, socket } = await connected();
    const listing = link.assistantModels("claude");
    const starting = link.startAssistant("claude", "sonnet");
    const plain = link.startAssistant("codex");
    const changing = link.setAssistantModel(1, "haiku");

    const sonnet = {
      id: "sonnet",
      name: "Sonnet 5.5",
      description: "Quick",
      default: false,
    };
    socket.reply(
      JSON.stringify({
        type: "assistant_models",
        id: 1,
        agent: "claude",
        models: [sonnet],
      }),
    );
    socket.reply(
      JSON.stringify({ type: "assistant_started", id: 2, conversation: 1 }),
    );
    socket.reply(
      JSON.stringify({ type: "assistant_started", id: 3, conversation: 2 }),
    );
    socket.reply(JSON.stringify({ type: "assistant_model_set", id: 4 }));

    expect(socket.sent).toEqual([
      { type: "assistant_models", id: 1, agent: "claude" },
      { type: "assistant_start", id: 2, agent: "claude", model: "sonnet" },
      { type: "assistant_start", id: 3, agent: "codex" },
      { type: "assistant_model", id: 4, conversation: 1, model: "haiku" },
    ]);
    await expect(listing).resolves.toEqual([sonnet]);
    await expect(starting).resolves.toBe(1);
    await expect(plain).resolves.toBe(2);
    await expect(changing).resolves.toBeUndefined();
  });

  it("types into a shell, resizes it and closes it", async () => {
    const { link, socket } = await connected();
    const typed = link.writeShell(3, "ls\r");
    const resized = link.resizeShell(3, 120, 40);
    const closed = link.closeShell(3);

    socket.reply(JSON.stringify({ type: "shell_written", id: 1 }));
    socket.reply(JSON.stringify({ type: "shell_resized", id: 2 }));
    socket.reply(JSON.stringify({ type: "shell_closed", id: 3 }));

    expect(socket.sent).toEqual([
      { type: "shell_write", id: 1, shell: 3, data: "ls\r" },
      { type: "shell_resize", id: 2, shell: 3, cols: 120, rows: 40 },
      { type: "shell_close", id: 3, shell: 3 },
    ]);
    await expect(Promise.all([typed, resized, closed])).resolves.toEqual([
      undefined,
      undefined,
      undefined,
    ]);
  });

  it("reads what a shell wrote, and how it ended", async () => {
    const { link, socket } = await connected();
    const reading = link.readShell(3);

    socket.reply(
      JSON.stringify({
        type: "shell_output",
        id: 1,
        data: "logout\r\n",
        ended: "the shell exited",
      }),
    );

    await expect(reading).resolves.toEqual({
      data: "logout\r\n",
      ended: "the shell exited",
    });
  });

  it("fails a shell request the engine refused", async () => {
    const { link, socket } = await connected();
    const typed = link.writeShell(9, "ls\r");

    socket.reply(
      JSON.stringify({ type: "error", id: 1, message: "no shell 9 is open" }),
    );

    await expect(typed).rejects.toThrow("no shell 9 is open");
  });

  it("reads what the machine's access service serves", async () => {
    const { link, socket } = await connected();
    const asking = link.machine();

    socket.reply(
      JSON.stringify({
        type: "machine",
        id: 1,
        ...wire,
        access: {
          service: "disrupt",
          log_file: "/var/log/viam.log",
          log_problem: null,
          config_file: "/etc/viam.json",
          config_problem: null,
          editable: false,
          edit_problem: "from Viam's cloud",
        },
      }),
    );

    await expect(asking).resolves.toMatchObject({
      access: {
        service: "disrupt",
        logFile: "/var/log/viam.log",
        logProblem: null,
        configFile: "/etc/viam.json",
        configProblem: null,
        editable: false,
        editProblem: "from Viam's cloud",
      },
    });
  });

  it("reads what the machine's sampler reads", async () => {
    const { link, socket } = await connected();
    const asking = link.machine();

    socket.reply(
      JSON.stringify({
        type: "machine",
        id: 1,
        ...wire,
        sampling: {
          service: "sampler",
          components: ["motor1", "enc1"],
          rate_hz: 1000,
          dropped: 12,
        },
      }),
    );

    await expect(asking).resolves.toMatchObject({
      sampling: {
        service: "sampler",
        components: ["motor1", "enc1"],
        rateHz: 1000,
        dropped: 12,
      },
    });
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

    socket.reply(
      JSON.stringify({
        type: "stopped",
        id: 1,
        teleop: [
          { service: "builtin", problem: null },
          { service: "planner", problem: "DoCommand failed: unknown command" },
        ],
      }),
    );

    expect(socket.sent).toEqual([{ type: "stop", id: 1 }]);
    await expect(stopping).resolves.toEqual({
      teleop: [
        { service: "builtin", problem: null },
        { service: "planner", problem: "DoCommand failed: unknown command" },
      ],
    });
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

describe("DataLink.control", () => {
  it("sends the component and the command", async () => {
    const { link, socket } = await connected();
    void link.control("motor1", { do: "motor_power", power: 0.3 });

    expect(socket.sent).toEqual([
      {
        type: "control",
        id: 1,
        component: "motor1",
        command: { do: "motor_power", power: 0.3 },
      },
    ]);
  });

  it("finishes when the engine says the component has done it", async () => {
    const { link, socket } = await connected();
    const grabbing = link.control("gripper1", { do: "gripper_grab" });

    socket.reply(JSON.stringify({ type: "controlled", id: 1, holding: true }));

    await expect(grabbing).resolves.toEqual({ holding: true });
  });

  it("lets a stop finish while a long move is still running", async () => {
    const { link, socket } = await connected();
    let moved = false;
    const moving = link
      .control("motor1", { do: "motor_go_for", rpm: 1, revolutions: 100 })
      .then(() => {
        moved = true;
      });
    const stopping = link.stop();

    socket.reply(JSON.stringify({ type: "stopped", id: 2 }));
    await stopping;
    const movedWhenStopped = moved;
    socket.reply(JSON.stringify({ type: "controlled", id: 1, holding: null }));
    await moving;

    expect([movedWhenStopped, moved]).toEqual([false, true]);
  });

  it("fails a command the engine could not carry out", async () => {
    const { link, socket } = await connected();
    const opening = link.control("cam1", { do: "gripper_open" });

    socket.reply(
      JSON.stringify({
        type: "error",
        id: 1,
        message: "Open is for a gripper, and cam1 is a camera",
      }),
    );

    await expect(opening).rejects.toThrow("Open is for a gripper");
  });

  it("fails a command when the socket closes", async () => {
    const { link, socket } = await connected();
    const moving = link.control("motor1", { do: "stop" });

    socket.close();

    await expect(moving).rejects.toThrow("data link closed");
  });

  it("is counted while it waits for its answer", async () => {
    const { link, socket } = await connected();
    const moving = link.control("motor1", { do: "stop" });
    const waiting = link.waiting;

    socket.reply(JSON.stringify({ type: "controlled", id: 1, holding: null }));
    await moving;

    expect([waiting, link.waiting]).toEqual([1, 0]);
  });
});

describe("DataLink.doCommand", () => {
  it("sends the component and the JSON object", async () => {
    const { link, socket } = await connected();
    void link.doCommand("generic1", { ping: 1 });

    expect(socket.sent).toEqual([
      {
        type: "do_command",
        id: 1,
        component: "generic1",
        command: { ping: 1 },
      },
    ]);
  });

  it("gives back the component's answer", async () => {
    const { link, socket } = await connected();
    const asking = link.doCommand("generic1", { ping: 1 });

    socket.reply(
      JSON.stringify({ type: "command_result", id: 1, result: { pong: 1 } }),
    );

    await expect(asking).resolves.toEqual({ pong: 1 });
  });

  it("fails when the engine could not send it", async () => {
    const { link, socket } = await connected();
    const asking = link.doCommand("nothing", {});

    socket.reply(
      JSON.stringify({
        type: "error",
        id: 1,
        message: "nothing is not on the machine",
      }),
    );

    await expect(asking).rejects.toThrow("nothing is not on the machine");
  });
});

/** A picture message as the data link encodes it; see `picture.rs`. */
function pictureMessage(id: number, source: string, bytes: number[]) {
  const header = new TextEncoder().encode(
    JSON.stringify({ source, mime: "image/jpeg", sources: [source] }),
  );
  const buffer = new ArrayBuffer(20 + header.length + bytes.length);
  const view = new DataView(buffer);
  view.setUint32(0, 0x31435044, true);
  view.setUint32(4, id, true);
  view.setBigInt64(8, 5n, true);
  view.setUint32(16, header.length, true);
  new Uint8Array(buffer, 20).set([...header, ...bytes]);
  return buffer;
}

describe("DataLink.image", () => {
  it("asks for the camera's sensor by name when one is given", async () => {
    const { link, socket } = await connected();
    void link.image("cam1", "depth");

    expect(socket.sent).toEqual([
      { type: "image", id: 1, component: "cam1", source: "depth" },
    ]);
  });

  it("asks for a picture newer than the one it has, by its time as a string", async () => {
    const { link, socket } = await connected();
    void link.image(
      "cam1",
      undefined,
      undefined,
      undefined,
      1763000000123456789n,
    );

    expect(socket.sent).toEqual([
      {
        type: "image",
        id: 1,
        component: "cam1",
        after_ns: "1763000000123456789",
      },
    ]);
  });

  it("gives back the picture answering it, told apart from a frame", async () => {
    const { link, socket } = await connected();
    const looking = link.image("cam1");

    socket.reply(pictureMessage(1, "color", [0xff, 0xd8]));
    const picture = await looking;

    expect([picture.source, [...picture.bytes]]).toEqual([
      "color",
      [0xff, 0xd8],
    ]);
  });

  it("counts as waiting until the picture arrives", async () => {
    const { link } = await connected();
    void link.image("cam1");

    expect(link.waiting).toBe(1);
  });

  it("leaves a frame asked for meanwhile waiting", async () => {
    const { link, socket } = await connected();
    void link.frame({ signals: [0], spanNs: 1, buckets: 1 });
    const looking = link.image("cam1");

    socket.reply(pictureMessage(2, "", [1]));
    await looking;

    expect(link.waiting).toBe(1);
  });

  it("fails when the camera could not answer", async () => {
    const { link, socket } = await connected();
    const looking = link.image("motor1");

    socket.reply(
      JSON.stringify({
        type: "error",
        id: 1,
        message: "motor1 is a rdk:component:motor, which has no pictures",
      }),
    );

    await expect(looking).rejects.toThrow("which has no pictures");
  });
});

describe("DataLink, machines this app runs", () => {
  it("asks to run a configuration file, and gives back the machine", async () => {
    const { link, socket } = await connected();
    const running = link.runMachine("~/robot/machine.json");

    socket.reply(
      JSON.stringify({
        type: "machine",
        id: 1,
        state: "connecting",
        address: "localhost:8080",
        problem: null,
        session: false,
        key_id: null,
        key_problem: null,
        resources: [],
        run: {
          config: "/home/me/robot/machine.json",
          running: true,
          exit: null,
        },
      }),
    );

    expect(socket.sent).toEqual([
      { type: "run", id: 1, config: "~/robot/machine.json" },
    ]);
    await expect(running).resolves.toMatchObject({
      run: { config: "/home/me/robot/machine.json", running: true, exit: null },
    });
  });

  it("asks for a stretch of the log with its times as strings", async () => {
    const { link, socket } = await connected();
    void link.logs({ t0Ns: 1_794_588_801_586_000_001n, t1Ns: 2n, limit: 50 });

    expect(socket.sent).toEqual([
      {
        type: "logs",
        id: 1,
        t0_ns: "1794588801586000001",
        t1_ns: "2",
        limit: 50,
      },
    ]);
  });

  it("asks for only the log entries wanted, by level and text", async () => {
    const { link, socket } = await connected();
    void link.logs({ t0Ns: 0n, t1Ns: 1n, minLevel: "warn", text: "motor" });

    expect(socket.sent).toEqual([
      {
        type: "logs",
        id: 1,
        t0_ns: "0",
        t1_ns: "1",
        min_level: "warn",
        text: "motor",
      },
    ]);
  });

  it("asks whether machines answer, and reads the answers in the order asked", async () => {
    const { link, socket } = await connected();
    const probing = link.probe(["a:8080", "b:8080"]);

    socket.reply(JSON.stringify({ type: "probed", id: 1, up: [false, true] }));

    expect(socket.sent).toEqual([
      { type: "probe", id: 1, addresses: ["a:8080", "b:8080"] },
    ]);
    await expect(probing).resolves.toEqual([false, true]);
  });

  it("fails a probe the engine refuses", async () => {
    const { link, socket } = await connected();
    const probing = link.probe([]);

    socket.reply(JSON.stringify({ type: "error", id: 1, message: "too many" }));

    await expect(probing).rejects.toThrow("too many");
  });

  it("makes a machine and gives back where its configuration is", async () => {
    const { link, socket } = await connected();
    const making = link.newMachine("bench arm", "simulated");
    const machine = {
      name: "bench arm",
      config: "/data/machines/bench arm.json",
      address: "localhost:8080",
      components: ["motor-1"],
      problem: null,
    };

    socket.reply(JSON.stringify({ type: "made", id: 1, machine }));

    expect(socket.sent).toEqual([
      { type: "new_machine", id: 1, name: "bench arm", parts: "simulated" },
    ]);
    await expect(making).resolves.toEqual(machine);
  });

  it("lists the machines made, and what is left after deleting one", async () => {
    const { link, socket } = await connected();
    const listing = link.madeMachines();
    const deleting = link.deleteMachine("arm");

    socket.reply(
      JSON.stringify({ type: "machines", id: 1, folder: "/m", machines: [] }),
    );
    socket.reply(
      JSON.stringify({ type: "machines", id: 2, folder: "/m", machines: [] }),
    );

    expect(socket.sent).toEqual([
      { type: "machines", id: 1 },
      { type: "delete_machine", id: 2, name: "arm" },
    ]);
    await expect(listing).resolves.toEqual({ folder: "/m", machines: [] });
    await expect(deleting).resolves.toEqual({ folder: "/m", machines: [] });
  });

  it("asks for a machine's dashboards, saves, shows and deletes them", async () => {
    const { link, socket } = await connected();
    const dashboard = { id: "d1", name: "Arm", layout: null };
    const listing = link.dashboards("localhost:8080", 4);
    const saving = link.saveDashboard("localhost:8080", dashboard, true);
    const showing = link.showDashboard("localhost:8080", "d1");
    const deleting = link.deleteDashboard("localhost:8080", "d1");
    const kept = (id: number) =>
      JSON.stringify({
        type: "dashboards",
        id,
        kept: true,
        revision: 5,
        shown: "d1",
        dashboards: [dashboard],
      });

    for (const id of [1, 2, 3, 4]) socket.reply(kept(id));

    expect(socket.sent).toEqual([
      { type: "dashboards", id: 1, machine: "localhost:8080", since: 4 },
      {
        type: "save_dashboard",
        id: 2,
        machine: "localhost:8080",
        dashboard,
        show: true,
      },
      {
        type: "show_dashboard",
        id: 3,
        machine: "localhost:8080",
        dashboard: "d1",
      },
      {
        type: "delete_dashboard",
        id: 4,
        machine: "localhost:8080",
        dashboard: "d1",
      },
    ]);
    const answer = {
      kept: true,
      revision: 5,
      shown: "d1",
      dashboards: [dashboard],
    };
    for (const asked of [listing, saving, showing, deleting])
      await expect(asked).resolves.toEqual(answer);
  });

  it("fails saving a dashboard the engine refuses", async () => {
    const { link, socket } = await connected();
    const saving = link.saveDashboard("m", { id: "d", name: "", layout: null });

    socket.reply(
      JSON.stringify({
        type: "error",
        id: 1,
        message: "a dashboard needs a name",
      }),
    );

    await expect(saving).rejects.toThrow("a dashboard needs a name");
  });

  it("fails making a machine the engine refuses", async () => {
    const { link, socket } = await connected();
    const making = link.newMachine("", "none");

    socket.reply(
      JSON.stringify({
        type: "error",
        id: 1,
        message: "a machine needs a name",
      }),
    );

    await expect(making).rejects.toThrow("a machine needs a name");
  });

  it("lists the versions of a configuration with their times as bigints", async () => {
    const { link, socket } = await connected();
    const listing = link.configVersions();

    socket.reply(
      JSON.stringify({
        type: "config_versions",
        id: 1,
        kept: true,
        versions: [{ t_ns: "1794588801586000001", source: "here", bytes: 120 }],
      }),
    );

    expect(socket.sent).toEqual([{ type: "config_versions", id: 1 }]);
    await expect(listing).resolves.toEqual({
      kept: true,
      versions: [{ tNs: 1794588801586000001n, source: "here", bytes: 120 }],
    });
  });

  it("asks for one version by its time, digit for digit", async () => {
    const { link, socket } = await connected();
    const reading = link.configVersion(1794588801586000001n);

    socket.reply(
      JSON.stringify({
        type: "config_version",
        id: 1,
        t_ns: "1794588801586000001",
        text: "{}",
      }),
    );

    expect(socket.sent).toEqual([
      { type: "config_version", id: 1, t_ns: "1794588801586000001" },
    ]);
    await expect(reading).resolves.toBe("{}");
  });

  it("reads log times as bigints, digit for digit", async () => {
    const { link, socket } = await connected();
    const reading = link.logs({ t0Ns: 0n, t1Ns: 1n });

    socket.reply(
      JSON.stringify({
        type: "logs",
        id: 1,
        total: 7,
        entries: [
          {
            t_ns: "1794588801586000001",
            level: "warn",
            logger: "rdk",
            caller: "a.go:1",
            message: "careful",
            fields: null,
          },
        ],
      }),
    );

    await expect(reading).resolves.toEqual({
      total: 7,
      entries: [
        {
          tNs: 1_794_588_801_586_000_001n,
          level: "warn",
          logger: "rdk",
          caller: "a.go:1",
          message: "careful",
          fields: null,
        },
      ],
    });
  });

  it("reads and saves a configuration", async () => {
    const { link, socket } = await connected();
    const reading = link.config();
    const saving = link.saveConfig('{"components":[]}');

    socket.reply(
      JSON.stringify({ type: "config", id: 1, path: "/a.json", text: "{}" }),
    );
    socket.reply(JSON.stringify({ type: "config_saved", id: 2 }));

    expect(socket.sent[1]).toEqual({
      type: "save_config",
      id: 2,
      text: '{"components":[]}',
    });
    await expect(reading).resolves.toEqual({ path: "/a.json", text: "{}" });
    await expect(saving).resolves.toBeUndefined();
  });

  it("fails only the request an error names", async () => {
    const { link, socket } = await connected();
    const reading = link.config();
    const saving = link.saveConfig("{");

    socket.reply(JSON.stringify({ type: "error", id: 2, message: "not JSON" }));
    socket.reply(
      JSON.stringify({ type: "config", id: 1, path: "/a.json", text: "{}" }),
    );

    await expect(saving).rejects.toThrow("not JSON");
    await expect(reading).resolves.toEqual({ path: "/a.json", text: "{}" });
  });

  it("fails them all when the socket closes", async () => {
    const { link, socket } = await connected();
    const asked = [
      link.logs({ t0Ns: 0n, t1Ns: 1n }),
      link.config(),
      link.saveConfig("{}"),
    ];

    socket.close();

    for (const request of asked) {
      await expect(request).rejects.toThrow("data link closed");
    }
    expect(link.waiting).toBe(0);
  });
});

describe("DataLink, agents", () => {
  const wireCall = {
    call: 3,
    agent: "Claude Code",
    tool: "control",
    words: "Turn motor1 1 revolution at 60 rpm",
    arguments: { component: "motor1" },
    group: "move",
    t_start_ns: "1794588801586000001",
    t_end_ns: null,
    state: "asking",
    decided_by: "rule",
    outcome: "",
    kind: "agent",
  };
  const call = {
    call: 3,
    agent: "Claude Code",
    tool: "control",
    words: "Turn motor1 1 revolution at 60 rpm",
    arguments: { component: "motor1" },
    group: "move",
    tStartNs: 1_794_588_801_586_000_001n,
    tEndNs: null,
    state: "asking",
    decidedBy: "rule",
    outcome: "",
    kind: "agent",
  };

  it("reads what agents are waiting on, with times as bigints", async () => {
    const { link, socket } = await connected();
    const reading = link.agents();

    socket.reply(
      JSON.stringify({
        type: "agents",
        id: 1,
        connected: 1,
        policy: { read: "allow", move: "ask" },
        asking: [wireCall],
        held_since_ns: null,
        command: "/opt/disrupt mcp",
        problem: null,
      }),
    );

    expect(socket.sent).toEqual([{ type: "agents", id: 1 }]);
    await expect(reading).resolves.toEqual({
      connected: 1,
      policy: { read: "allow", move: "ask" },
      asking: [call],
      heldSinceNs: null,
      command: "/opt/disrupt mcp",
      problem: null,
    });
  });

  it("allows agents again and reads back that nothing is held", async () => {
    const { link, socket } = await connected();
    const allowing = link.allowAgents();

    socket.reply(
      JSON.stringify({
        type: "agents",
        id: 1,
        connected: 1,
        policy: { read: "allow", move: "ask" },
        asking: [],
        held_since_ns: null,
        command: null,
        problem: null,
      }),
    );

    expect(socket.sent).toEqual([{ type: "allow_agents", id: 1 }]);
    await expect(allowing).resolves.toMatchObject({ heldSinceNs: null });
  });

  it("reads when Stop began holding agents, to the nanosecond", async () => {
    const { link, socket } = await connected();
    const reading = link.agents();

    socket.reply(
      JSON.stringify({
        type: "agents",
        id: 1,
        connected: 1,
        policy: { read: "allow", move: "ask" },
        asking: [],
        held_since_ns: "1795096923123456789",
        command: null,
        problem: null,
      }),
    );

    await expect(reading).resolves.toMatchObject({
      heldSinceNs: 1_795_096_923_123_456_789n,
    });
  });

  it("sets a rule and reads back the rules in force", async () => {
    const { link, socket } = await connected();
    const setting = link.setRule("move", "allow");

    socket.reply(
      JSON.stringify({
        type: "agents",
        id: 1,
        connected: 0,
        policy: { read: "allow", move: "allow" },
        asking: [],
        held_since_ns: null,
        command: null,
        problem: "not served",
      }),
    );

    expect(socket.sent).toEqual([
      { type: "rule", id: 1, group: "move", rule: "allow" },
    ]);
    await expect(setting).resolves.toMatchObject({
      policy: { move: "allow" },
    });
  });

  it("answers a question and says whether it was still waiting", async () => {
    const { link, socket } = await connected();
    const deciding = link.decide(3, false);

    socket.reply(JSON.stringify({ type: "decided", id: 1, found: false }));

    expect(socket.sent).toEqual([
      { type: "decide", id: 1, call: 3, allow: false },
    ]);
    await expect(deciding).resolves.toBe(false);
  });

  it("asks for the calls of a stretch of time, with an end time when they ended", async () => {
    const { link, socket } = await connected();
    const reading = link.calls({ t0Ns: 1n, t1Ns: 2n, limit: 20 });

    socket.reply(
      JSON.stringify({
        type: "calls",
        id: 1,
        total: 4,
        calls: [
          { ...wireCall, state: "done", t_end_ns: "1794588801586000009" },
        ],
      }),
    );

    expect(socket.sent).toEqual([
      { type: "calls", id: 1, t0_ns: "1", t1_ns: "2", limit: 20 },
    ]);
    await expect(reading).resolves.toEqual({
      total: 4,
      calls: [{ ...call, state: "done", tEndNs: 1_794_588_801_586_000_009n }],
    });
  });

  it("fails an agent request an error names, and every one when the socket closes", async () => {
    const { link, socket } = await connected();
    const deciding = link.decide(3, true);
    const reading = link.agents();

    socket.reply(JSON.stringify({ type: "error", id: 1, message: "nope" }));
    socket.close();

    await expect(deciding).rejects.toThrow("nope");
    await expect(reading).rejects.toThrow("data link closed");
    expect(link.waiting).toBe(0);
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

describe("DataLink.connect, to play a recording back", () => {
  it("names the recording in the address, escaped", async () => {
    const connecting = DataLink.connect(
      { url: "ws://engine", token: "t" },
      undefined,
      "kept/arm test.mcap",
    );
    FakeSocket.last.open();
    await connecting;

    expect(FakeSocket.last.url).toBe(
      "ws://engine/?token=t&recording=kept%2Farm%20test.mcap",
    );
  });

  it("says why the engine closed the link when it said so first", async () => {
    const { link, socket } = await connected();
    const asking = link.recording();
    socket.reply(
      JSON.stringify({
        type: "error",
        id: null,
        message: "cannot play back the recording: it is missing",
      }),
    );
    socket.close();

    await expect(asking).rejects.toThrow(
      "cannot play back the recording: it is missing",
    );
  });
});

describe("DataLink.recording", () => {
  it("reads what is being recorded, with times as bigints", async () => {
    const { link, socket } = await connected();
    const asking = link.recording();
    const id = socket.sent[0].id;
    socket.reply(
      JSON.stringify({
        type: "recording",
        id,
        folder: "/data/recordings",
        auto: {
          file: "auto/a.mcap",
          name: "",
          machine: "bench:8080",
          started_ns: "1763000000123456789",
        },
        named: null,
        problem: null,
        episode: null,
      }),
    );

    expect(await asking).toEqual({
      folder: "/data/recordings",
      auto: {
        file: "auto/a.mcap",
        name: "",
        machine: "bench:8080",
        startedNs: 1763000000123456789n,
      },
      named: null,
      problem: null,
      episode: null,
    });
  });

  it("reads the episode begun and not yet ended", async () => {
    const { link, socket } = await connected();
    const asking = link.recording();
    socket.reply(
      JSON.stringify({
        type: "recording",
        id: socket.sent[0].id,
        folder: "/r",
        auto: null,
        named: null,
        problem: null,
        episode: {
          episode: 4,
          name: "Episode 4",
          machine: "bench:8080",
          started_ns: "1763000000123456789",
        },
      }),
    );

    expect((await asking).episode).toEqual({
      episode: 4,
      name: "Episode 4",
      machine: "bench:8080",
      startedNs: 1763000000123456789n,
    });
  });
});

describe("DataLink.recordings", () => {
  it("reads each file's times as bigints, or null while it is written", async () => {
    const { link, socket } = await connected();
    const asking = link.recordings();
    const id = socket.sent[0].id;
    socket.reply(
      JSON.stringify({
        type: "recordings",
        id,
        files: [
          {
            file: "kept/run.mcap",
            name: "run",
            kept: true,
            machine: "bench:8080",
            t0_ns: "1763000000000000001",
            t1_ns: "1763000000000000002",
            bytes: 2048,
            writing: false,
            problem: null,
            episodes: [
              {
                episode: 2,
                name: "stall",
                t0_ns: "1763000000000000001",
                t1_ns: "1763000000000000002",
              },
            ],
          },
          {
            file: "auto/now.mcap",
            name: "now",
            kept: false,
            machine: null,
            t0_ns: null,
            t1_ns: null,
            bytes: 10,
            writing: true,
            problem: null,
            episodes: [],
          },
        ],
      }),
    );

    const files = await asking;

    expect(files.map((f) => [f.t0Ns, f.t1Ns])).toEqual([
      [1763000000000000001n, 1763000000000000002n],
      [null, null],
    ]);
    expect(files.map((f) => f.episodes)).toEqual([
      [
        {
          episode: 2,
          name: "stall",
          t0Ns: 1763000000000000001n,
          t1Ns: 1763000000000000002n,
        },
      ],
      [],
    ]);
  });
});

const WIRE_EPISODE = {
  episode: 3,
  name: "overshoot",
  t0_ns: "1763000000000000001",
  t1_ns: "1763000000000000009",
  note: "kd 0.05\nload 2 kg",
  by: "Claude Code",
};
const EPISODE = {
  episode: 3,
  name: "overshoot",
  t0Ns: 1763000000000000001n,
  t1Ns: 1763000000000000009n,
  note: "kd 0.05\nload 2 kg",
  by: "Claude Code",
};

describe("DataLink.episodes", () => {
  it("sends the stretch digit for digit and reads the episodes in it", async () => {
    const { link, socket } = await connected();
    const asking = link.episodes({
      t0Ns: 1763000000000000001n,
      t1Ns: 1763000000000000009n,
    });
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({
        type: "episodes",
        id: sent.id,
        episodes: [WIRE_EPISODE],
        open: {
          episode: 4,
          name: "Episode 4",
          machine: "bench:8080",
          started_ns: "1763000000000000010",
        },
      }),
    );

    expect([sent.type, sent.t0_ns, sent.t1_ns]).toEqual([
      "episodes",
      "1763000000000000001",
      "1763000000000000009",
    ]);
    expect(await asking).toEqual({
      episodes: [EPISODE],
      open: {
        episode: 4,
        name: "Episode 4",
        machine: "bench:8080",
        startedNs: 1763000000000000010n,
      },
    });
  });
});

describe("DataLink.markEpisode", () => {
  it("sends the stretch and the name, and reads the episode marked", async () => {
    const { link, socket } = await connected();
    const marking = link.markEpisode({
      name: "overshoot",
      t0Ns: 1763000000000000001n,
      t1Ns: 1763000000000000009n,
    });
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({ type: "episode", id: sent.id, episode: WIRE_EPISODE }),
    );

    expect([sent.type, sent.name, sent.t0_ns, sent.t1_ns]).toEqual([
      "mark_episode",
      "overshoot",
      "1763000000000000001",
      "1763000000000000009",
    ]);
    expect(await marking).toEqual(EPISODE);
  });

  it("fails with the engine's words when there is no machine", async () => {
    const { link, socket } = await connected();
    const marking = link.markEpisode({ t0Ns: 1n, t1Ns: 2n });
    socket.reply(
      JSON.stringify({
        type: "error",
        id: socket.sent[0].id,
        message: "an episode is marked on a machine: connect to one first",
      }),
    );

    await expect(marking).rejects.toThrow("connect to one first");
  });
});

describe("DataLink.beginEpisode and endEpisode", () => {
  it("begins one and reads it from what is being recorded", async () => {
    const { link, socket } = await connected();
    const beginning = link.beginEpisode();
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({
        type: "recording",
        id: sent.id,
        folder: "/r",
        auto: null,
        named: null,
        problem: null,
        episode: {
          episode: 4,
          name: "Episode 4",
          machine: "bench:8080",
          started_ns: "5",
        },
      }),
    );

    expect([sent.type, (await beginning).episode?.name]).toEqual([
      "begin_episode",
      "Episode 4",
    ]);
  });

  it("ends it and reads the episode kept", async () => {
    const { link, socket } = await connected();
    const ending = link.endEpisode();
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({ type: "episode", id: sent.id, episode: WIRE_EPISODE }),
    );

    expect([sent.type, await ending]).toEqual(["end_episode", EPISODE]);
  });
});

describe("DataLink.renameEpisode and deleteEpisode", () => {
  it("sends the episode's number and its new name", async () => {
    const { link, socket } = await connected();
    const renaming = link.renameEpisode(3, "overshoot");
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({ type: "episode", id: sent.id, episode: WIRE_EPISODE }),
    );

    expect([sent.type, sent.episode, sent.name, await renaming]).toEqual([
      "rename_episode",
      3,
      "overshoot",
      EPISODE,
    ]);
  });

  it("sends the episode's number and its note", async () => {
    const { link, socket } = await connected();
    const noting = link.noteEpisode(3, "kd 0.05\nload 2 kg");
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({ type: "episode", id: sent.id, episode: WIRE_EPISODE }),
    );

    expect([sent.type, sent.episode, sent.note, await noting]).toEqual([
      "note_episode",
      3,
      "kd 0.05\nload 2 kg",
      EPISODE,
    ]);
  });

  it("resolves once the episode is deleted", async () => {
    const { link, socket } = await connected();
    const deleting = link.deleteEpisode(3);
    const sent = socket.sent[0];
    socket.reply(JSON.stringify({ type: "episode_deleted", id: sent.id }));

    expect([sent.type, sent.episode, await deleting]).toEqual([
      "delete_episode",
      3,
      undefined,
    ]);
  });
});

describe("DataLink.record", () => {
  it("sends the name and reads the recording started", async () => {
    const { link, socket } = await connected();
    const asking = link.record("arm test");
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({
        type: "recording",
        id: sent.id,
        folder: "/r",
        auto: null,
        named: {
          file: "kept/arm test.mcap",
          name: "arm test",
          machine: "bench:8080",
          started_ns: "5",
        },
        problem: null,
        episode: null,
      }),
    );

    expect([sent.type, sent.name, (await asking).named?.file]).toEqual([
      "record",
      "arm test",
      "kept/arm test.mcap",
    ]);
  });

  it("fails with the engine's words when there is nothing to record", async () => {
    const { link, socket } = await connected();
    const asking = link.record("run");
    socket.reply(
      JSON.stringify({
        type: "error",
        id: socket.sent[0].id,
        message: "there is nothing to record: connect to a machine first",
      }),
    );

    await expect(asking).rejects.toThrow("connect to a machine first");
  });
});

describe("DataLink.keep", () => {
  it("resolves with the recording's new file", async () => {
    const { link, socket } = await connected();
    const keeping = link.keep("auto/a.mcap");
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({ type: "kept", id: sent.id, file: "kept/a.mcap" }),
    );

    expect([sent.file, await keeping]).toEqual(["auto/a.mcap", "kept/a.mcap"]);
  });
});

describe("DataLink.find", () => {
  it("sends what to look for and reads each stretch's times digit for digit", async () => {
    const { link, socket } = await connected();
    const finding = link.find({
      signal: "motor1/current",
      side: "above",
      value: 2,
    });
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({
        type: "found",
        id: sent.id,
        recordings: [
          {
            file: "auto/a.mcap",
            unit: "A",
            stretches: [
              {
                t0_ns: "1763000000123456789",
                t1_ns: "1763000002123456789",
                extreme: 2.41,
              },
            ],
            more: 3,
          },
        ],
        searched: 2,
        writing: 1,
        unread: 0,
      }),
    );

    expect([sent.type, sent.signal, sent.side, sent.value]).toEqual([
      "find",
      "motor1/current",
      "above",
      2,
    ]);
    expect(await finding).toEqual({
      recordings: [
        {
          file: "auto/a.mcap",
          unit: "A",
          stretches: [
            {
              t0Ns: 1763000000123456789n,
              t1Ns: 1763000002123456789n,
              extreme: 2.41,
            },
          ],
          more: 3,
        },
      ],
      searched: 2,
      writing: 1,
      unread: 0,
    });
  });

  it("fails with the engine's words when recording is off", async () => {
    const { link, socket } = await connected();
    const finding = link.find({ signal: "a", side: "below", value: 0 });
    socket.reply(
      JSON.stringify({
        type: "error",
        id: socket.sent[0].id,
        message: "recording is turned off",
      }),
    );

    await expect(finding).rejects.toThrow("recording is turned off");
  });
});

describe("DataLink alerts", () => {
  it("reads the alerts set, and since when each is past its value", async () => {
    const { link, socket } = await connected();
    const listing = link.alerts();
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({
        type: "alerts",
        id: sent.id,
        alerts: [
          {
            alert: 3,
            signal: "motor1/current",
            side: "above",
            value: 2,
            since_ns: "1763000000123456789",
          },
          {
            alert: 4,
            signal: "battery",
            side: "below",
            value: 11.5,
            since_ns: null,
          },
        ],
      }),
    );

    expect([sent.type, await listing]).toEqual([
      "alerts",
      [
        {
          alert: 3,
          signal: "motor1/current",
          side: "above",
          value: 2,
          sinceNs: 1763000000123456789n,
        },
        {
          alert: 4,
          signal: "battery",
          side: "below",
          value: 11.5,
          sinceNs: null,
        },
      ],
    ]);
  });

  it("sends what to watch for and reads the alert set", async () => {
    const { link, socket } = await connected();
    const setting = link.setAlert({
      signal: "motor1/current",
      side: "above",
      value: 2,
    });
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({
        type: "alert",
        id: sent.id,
        alert: {
          alert: 3,
          signal: "motor1/current",
          side: "above",
          value: 2,
          since_ns: null,
        },
      }),
    );

    expect([sent.type, sent.signal, sent.side, sent.value]).toEqual([
      "set_alert",
      "motor1/current",
      "above",
      2,
    ]);
    expect((await setting).alert).toBe(3);
  });

  it("sends the number of the alert to delete", async () => {
    const { link, socket } = await connected();
    const deleting = link.deleteAlert(3);
    const sent = socket.sent[0];
    socket.reply(JSON.stringify({ type: "alert_deleted", id: sent.id }));

    expect([sent.type, sent.alert, await deleting]).toEqual([
      "delete_alert",
      3,
      undefined,
    ]);
  });

  it("fails with the engine's words when no machine is connected", async () => {
    const { link, socket } = await connected();
    const setting = link.setAlert({ signal: "a", side: "above", value: 2 });
    socket.reply(
      JSON.stringify({
        type: "error",
        id: socket.sent[0].id,
        message: "connect to a machine first",
      }),
    );

    await expect(setting).rejects.toThrow("connect to a machine first");
  });
});

describe("DataLink.recordedSignals", () => {
  it("reads the signals the recordings hold", async () => {
    const { link, socket } = await connected();
    const listing = link.recordedSignals();
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({
        type: "recorded_signals",
        id: sent.id,
        signals: [{ name: "motor1/current", unit: "A" }],
      }),
    );

    expect([sent.type, await listing]).toEqual([
      "recorded_signals",
      [{ name: "motor1/current", unit: "A" }],
    ]);
  });
});

describe("DataLink.cameras", () => {
  it("reads the cameras there are pictures of", async () => {
    const { link, socket } = await connected();
    const listing = link.cameras();
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({
        type: "cameras",
        id: sent.id,
        cameras: ["cam1", "wrist"],
      }),
    );

    expect([sent.type, await listing]).toEqual(["cameras", ["cam1", "wrist"]]);
  });

  it("reads the obstacles the machine reports, and how each store is followed", async () => {
    const { link, socket } = await connected();
    const asking = link.obstacles(41, 1_763_000_000_123_456_789n);
    const sent = socket.sent[0];
    const obstacles = [
      {
        service: "world",
        uuid: "626f782d303031",
        name: "static-box",
        parent: "world",
        placement: {
          x: -5000,
          y: 0,
          z: 0,
          rotation: { w: 1, x: 0, y: 0, z: 0 },
        },
        geometry: null,
        colour: [255, 0, 0],
        opacity: 0.5,
        invisible: false,
      },
    ];
    const stores = [{ store: "world", state: "streaming", since_ns: "12" }];
    socket.reply(
      JSON.stringify({
        type: "obstacles",
        id: sent.id,
        revision: 42,
        obstacles,
        stores,
      }),
    );

    expect([sent.type, sent.since, sent.at_ns, await asking]).toEqual([
      "obstacles",
      41,
      "1763000000123456789",
      { revision: 42, obstacles, stores },
    ]);
  });

  it("reads the machine's frame system with its revision", async () => {
    const { link, socket } = await connected();
    const asking = link.frameSystem();
    const sent = socket.sent[0];
    const system = {
      frames: [
        {
          name: "cam1",
          parent: "world",
          offset: { x: 1, y: 2, z: 3, rotation: { w: 1, x: 0, y: 0, z: 0 } },
          geometry: null,
          model: null,
          inputs: [],
        },
      ],
    };
    socket.reply(
      JSON.stringify({ type: "frames", id: sent.id, revision: 3, system }),
    );

    expect([sent.type, await asking]).toEqual([
      "frames",
      { revision: 3, system },
    ]);
  });
});

describe("DataLink.image, through a vision service", () => {
  it("names the service and leaves the sensor to it", async () => {
    const { link, socket } = await connected();
    void link.image("cam1", undefined, undefined, "finder");

    expect(socket.sent).toEqual([
      { type: "image", id: 1, component: "cam1", vision: "finder" },
    ]);
  });
});

describe("DataLink.visionServices", () => {
  it("reads the vision services whose own camera it is", async () => {
    const { link, socket } = await connected();
    const listing = link.visionServices("cam1");
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({
        type: "vision",
        id: sent.id,
        services: [
          {
            name: "finder",
            detections: true,
            classifications: false,
            segments: false,
          },
        ],
      }),
    );

    expect([sent, await listing]).toEqual([
      { type: "vision", id: sent.id, camera: "cam1" },
      [
        {
          name: "finder",
          detections: true,
          classifications: false,
          segments: false,
        },
      ],
    ]);
  });

  it("counts as waiting until the list arrives", async () => {
    const { link } = await connected();
    void link.visionServices("cam1");

    expect(link.waiting).toBe(1);
  });
});

describe("DataLink.image, played back", () => {
  it("sends the time asked for as a string, digit for digit", async () => {
    const { link, socket } = await connected();
    void link.image("cam1", undefined, 1763000000123456789n).catch(() => {});

    expect(socket.sent[0].at_ns).toBe("1763000000123456789");
  });
});

describe("DataLink.step", () => {
  it("sends the motor, speed and time, and reads the run", async () => {
    const { link, socket } = await connected();
    const stepping = link.step("motor1", 60, 2);
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({
        type: "step",
        id: sent.id,
        from_ns: "1763000000123456789",
        held_ms: 2000.5,
        target: 60,
        speeds: [
          [-20, 0],
          [0, 1.5],
        ],
        rise_ms: 512.25,
        overshoot: 0.04,
        settling_ms: null,
        steady_error: -0.3,
        sampled: true,
      }),
    );

    expect([sent.type, sent.motor, sent.rpm, sent.seconds]).toEqual([
      "step",
      "motor1",
      60,
      2,
    ]);
    expect(await stepping).toEqual({
      fromNs: 1763000000123456789n,
      heldMs: 2000.5,
      target: 60,
      speeds: [
        [-20, 0],
        [0, 1.5],
      ],
      riseMs: 512.25,
      overshoot: 0.04,
      settlingMs: null,
      steadyError: -0.3,
      sampled: true,
    });
  });

  it("fails with the engine's words when Stop ended it", async () => {
    const { link, socket } = await connected();
    const stepping = link.step("motor1", 60, 2);
    socket.reply(
      JSON.stringify({
        type: "error",
        id: socket.sent[0].id,
        message: "the step was stopped",
      }),
    );

    await expect(stepping).rejects.toThrow("the step was stopped");
  });
});

describe("DataLink.gains", () => {
  it("reads a motor without a control loop as null", async () => {
    const { link, socket } = await connected();
    const asking = link.gains("motor2");
    socket.reply(
      JSON.stringify({
        type: "gains",
        id: socket.sent[0].id,
        motor: "motor2",
        gains: null,
      }),
    );

    expect(await asking).toBeNull();
  });

  it("sends new gains alongside the motor", async () => {
    const { link, socket } = await connected();
    void link.setGains("motor1", { p: 0.1, i: 0.5, d: 0 }).catch(() => {});

    const { type, motor, p, i, d } = socket.sent[0];
    expect({ type, motor, p, i, d }).toEqual({
      type: "set_gains",
      motor: "motor1",
      p: 0.1,
      i: 0.5,
      d: 0,
    });
  });
});

describe("DataLink plans", () => {
  const wirePlan = {
    plan: 3,
    component: "arm1",
    goal: {
      frame: "world",
      pose: { x: 1, y: 2, z: 3, o_x: 0, o_y: 0, o_z: -1, theta: 0 },
    },
    steps: [[0], [10]],
    units: ["deg"],
    travel: [10],
    path_mm: 120.5,
    touching: [],
    unchecked: [],
    planned_ms: 14,
    t_ns: "1763000000123456789",
  };

  it("asks for a plan with the arm and its goal, and reads the plan back", async () => {
    const { link, socket } = await connected();
    const plan = link.plan("arm1", wirePlan.goal);

    socket.reply(JSON.stringify({ type: "plan", id: 1, plan: wirePlan }));

    expect(socket.sent).toEqual([
      { type: "plan", id: 1, component: "arm1", goal: wirePlan.goal },
    ]);
    await expect(plan).resolves.toMatchObject({
      plan: 3,
      pathMm: 120.5,
      tNs: 1763000000123456789n,
    });
  });

  it("looks a kept plan up by its number", async () => {
    const { link, socket } = await connected();
    const plan = link.planned(3);

    socket.reply(JSON.stringify({ type: "plan", id: 1, plan: wirePlan }));

    expect(socket.sent).toEqual([{ type: "planned", id: 1, plan: 3 }]);
    await expect(plan).resolves.toMatchObject({ plan: 3 });
  });

  it("runs a plan and answers once it ran", async () => {
    const { link, socket } = await connected();
    const ran = link.runPlan(3);

    socket.reply(JSON.stringify({ type: "plan_ran", id: 1 }));

    expect(socket.sent).toEqual([{ type: "run_plan", id: 1, plan: 3 }]);
    await expect(ran).resolves.toBeUndefined();
  });

  it("runs a plan no faster than the speed it was shown at", async () => {
    const { link, socket } = await connected();
    const ran = link.runPlan(3, 7.5);

    socket.reply(JSON.stringify({ type: "plan_ran", id: 1 }));

    expect(socket.sent).toEqual([
      { type: "run_plan", id: 1, plan: 3, speed_deg_s: 7.5 },
    ]);
    await expect(ran).resolves.toBeUndefined();
  });

  it("reads the machine's speed limit", async () => {
    const { link, socket } = await connected();
    const limit = link.moveLimit();

    socket.reply(
      JSON.stringify({
        type: "move_limit",
        id: 1,
        speed_deg_s: 10,
        accel_deg_s2: 20,
      }),
    );

    expect(socket.sent).toEqual([{ type: "move_limit", id: 1 }]);
    await expect(limit).resolves.toEqual({ speedDegS: 10, accelDegS2: 20 });
  });

  it("sets the machine's speed limit and gives back the one set", async () => {
    const { link, socket } = await connected();
    const limit = link.setMoveLimit(25);

    socket.reply(
      JSON.stringify({
        type: "move_limit",
        id: 1,
        speed_deg_s: 25,
        accel_deg_s2: 50,
      }),
    );

    expect(socket.sent).toEqual([
      { type: "set_move_limit", id: 1, speed_deg_s: 25 },
    ]);
    await expect(limit).resolves.toEqual({ speedDegS: 25, accelDegS2: 50 });
  });

  it("says why a plan was not run", async () => {
    const { link, socket } = await connected();
    const ran = link.runPlan(3);

    socket.reply(
      JSON.stringify({
        type: "error",
        id: 1,
        message: "arm1 has moved since the plan was made",
      }),
    );

    await expect(ran).rejects.toThrow("arm1 has moved since the plan was made");
  });
});

describe("DataLink.sourceLaunch", () => {
  it("names the way and distribution asked for, and asks Docker again when told to look", async () => {
    const { link, socket } = await connected();
    const starting = link.sourceLaunchStart(
      "foxglove",
      "docker:orbstack:new",
      "humble",
    );
    const reply = (id: number) =>
      JSON.stringify({
        type: "source_launch",
        id,
        state: "idle",
        kind: null,
        way: null,
        url: null,
        problem: null,
      });
    socket.reply(reply(1));
    await starting;
    const looked = link.sourceLaunch(true);
    socket.reply(reply(2));
    await looked;
    expect(socket.sent).toEqual([
      {
        type: "source_launch_start",
        id: 1,
        kind: "foxglove",
        way: "docker:orbstack:new",
        distro: "humble",
      },
      { type: "source_launch", id: 2, look: true },
    ]);
  });

  it("starts a bridge of the kind asked and reads how it stands", async () => {
    const { link, socket } = await connected();
    const starting = link.sourceLaunchStart("rosbridge");

    socket.reply(
      JSON.stringify({
        type: "source_launch",
        id: 1,
        state: "starting",
        kind: "rosbridge",
        way: "ROS 2 Jazzy",
        url: "ws://localhost:9090",
        problem: null,
        log: [],
        offers: [],
      }),
    );

    expect(socket.sent).toEqual([
      { type: "source_launch_start", id: 1, kind: "rosbridge" },
    ]);
    await expect(starting).resolves.toMatchObject({
      state: "starting",
      url: "ws://localhost:9090",
    });
  });

  it("rejects saying why a bridge cannot be started", async () => {
    const { link, socket } = await connected();
    const starting = link.sourceLaunchStart("foxglove");

    socket.reply(
      JSON.stringify({
        type: "error",
        id: 1,
        message: "Ports 8765 to 8784 are all taken on this computer",
      }),
    );

    await expect(starting).rejects.toThrow("Ports 8765 to 8784 are all taken");
  });

  it("asks how the bridge stands and stops it", async () => {
    const { link, socket } = await connected();
    const asking = link.sourceLaunch();
    const stopping = link.sourceLaunchStop();
    const idle = {
      type: "source_launch",
      state: "idle",
      kind: null,
      way: null,
      url: null,
      problem: null,
    };

    socket.reply(JSON.stringify({ ...idle, id: 2 }));
    socket.reply(JSON.stringify({ ...idle, id: 1 }));

    expect(socket.sent).toEqual([
      { type: "source_launch", id: 1 },
      { type: "source_launch_stop", id: 2 },
    ]);
    await expect(asking).resolves.toMatchObject({ state: "idle", log: [] });
    await expect(stopping).resolves.toMatchObject({ state: "idle" });
  });
});

describe("DataLink.exportRange", () => {
  it("sends the range's ends as strings, digit for digit, and reads how the export stands", async () => {
    const { link, socket } = await connected();
    const started = link.exportRange({
      path: "/data/run-1.000-2.000.mcap",
      rangeNs: [1763400000123456789n, 1763400002000000001n],
      topics: null,
      replace: false,
    });
    const sent = socket.sent[0];
    socket.reply(
      JSON.stringify({
        type: "source_export",
        id: sent.id,
        export: {
          state: "writing",
          path: "/data/run-1.000-2.000.mcap",
          done: 0,
          messages: 0,
          bytes: 0,
        },
      }),
    );

    expect(sent).toMatchObject({
      type: "source_export",
      path: "/data/run-1.000-2.000.mcap",
      range_ns: ["1763400000123456789", "1763400002000000001"],
      topics: null,
      replace: false,
    });
    expect(await started).toEqual({
      state: "writing",
      path: "/data/run-1.000-2.000.mcap",
      done: 0,
      messages: 0,
      bytes: 0,
    });
  });

  it("asks how it stands and cancels it", async () => {
    const { link, socket } = await connected();
    const asked = link.exportState();
    socket.reply(
      JSON.stringify({
        type: "source_export",
        id: socket.sent[0].id,
        export: { state: "idle" },
      }),
    );
    const cancelled = link.cancelExport();
    socket.reply(
      JSON.stringify({
        type: "source_export",
        id: socket.sent[1].id,
        export: { state: "cancelled", path: "/c.mcap" },
      }),
    );

    expect(socket.sent.map((s) => s.type)).toEqual([
      "source_export_state",
      "source_export_cancel",
    ]);
    expect([await asked, await cancelled]).toEqual([
      { state: "idle" },
      { state: "cancelled", path: "/c.mcap" },
    ]);
  });
});
