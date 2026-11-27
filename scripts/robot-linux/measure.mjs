// Measures what the app gets from a machine through its engine, at the data link: how
// long connecting takes, readings a second per component, the machine's clock against
// this one's, pictures and point clouds a second and how old each is on arrival, and
// how long a Stop takes to be answered and to reach the machine, how long a command
// takes while point clouds fill the link, the bytes a second the robot sends with no
// camera shown and with one, and every time the app counted the machine as lost
// meanwhile. A request that fails is counted, not fatal.
//
//   node scripts/robot-linux/measure.mjs <address> [engine port] [token]
//
// The engine must be running (`disrupt-headless`, DISRUPT_PORT and DISRUPT_TOKEN). The
// machine is expected to have the rehearsal robot's parts (`robot.json`): clockcam,
// overhead, clock1, and motor1 read by the sampler. Prints one JSON object.
//
// ONLY names the parts to measure, by comma: readings, pictures, clouds, stop,
// commands, bytes; all of them unless set. `bytes` reads the robot's own interface
// through `docker exec`, so it needs CONTAINER, the rehearsal container's name.

const [address, port = "4805", token = "rehearsal"] = process.argv.slice(2);
const only = process.env.ONLY?.split(",");
const measuring = (part) => !only || only.includes(part);
const container = process.env.CONTAINER;
if (!address) {
  console.error("usage: measure.mjs <address> [engine port] [token]");
  process.exit(2);
}

const socket = new WebSocket(`ws://127.0.0.1:${port}/?token=${token}`);
socket.binaryType = "arraybuffer";
const waiting = new Map();
let nextId = 1;
socket.onmessage = ({ data }) => {
  const arrived = Date.now();
  let id;
  let reply;
  if (data instanceof ArrayBuffer) {
    id = new DataView(data).getUint32(4, true);
    reply = {
      bytes: data.byteLength,
      t_ns: new DataView(data).getBigInt64(8, true),
    };
  } else {
    reply = JSON.parse(data);
    // The catalog is the one reply without an id; only one is asked for at a time.
    id = reply.id ?? reply.type;
  }
  const done = waiting.get(id);
  if (!done) return;
  waiting.delete(id);
  done({ reply, arrived });
};
await new Promise((resolve, reject) => {
  socket.onopen = resolve;
  socket.onerror = reject;
});

/** Sends `request` and gives its reply and when it arrived. */
function ask(request) {
  const id = request.type === "catalog" ? "catalog" : nextId++;
  return new Promise((resolve) => {
    waiting.set(id, resolve);
    socket.send(JSON.stringify({ ...request, id }));
  });
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const pct = (values, p) => {
  if (values.length === 0) return null;
  const sorted = [...values].sort((a, b) => a - b);
  return (
    Math.round(
      sorted[
        Math.min(sorted.length - 1, Math.floor((p / 100) * sorted.length))
      ] * 10,
    ) / 10
  );
};
const nowNs = () => BigInt(Date.now()) * 1_000_000n;

const result = { address };

// Connecting.
const started = Date.now();
await ask({ type: "connect", address });
let machine;
for (;;) {
  machine = (await ask({ type: "machine" })).reply;
  if (machine.state === "connected") break;
  if (Date.now() - started > 60_000)
    throw new Error(`not connected: ${machine.problem}`);
  await sleep(50);
}
result.connect_ms = Date.now() - started;

// Watches the connection for the rest of the run: a link that stalls longer than a
// call may take makes the app count the machine as lost and connect again.
const lost = [];
let watching = true;
const watcher = (async () => {
  let was = "connected";
  while (watching) {
    const { reply } = await ask({ type: "machine" });
    if (reply.state !== was && reply.state !== "connected")
      lost.push(reply.problem);
    was = reply.state;
    await sleep(250);
  }
})();
await sleep(6000);

// Readings a second, per signal, over the last five seconds.
const catalog = (await ask({ type: "catalog" })).reply;
const mine = catalog.signals.filter((s) => s.source === address);
// Ending a second ago, since the sampler's batches arrive a little after they are read.
const t1 = nowNs() - 1_000_000_000n;
const t0 = t1 - 5_000_000_000n;
if (measuring("readings")) {
  const read = (
    await ask({
      type: "read",
      signals: mine.map((s) => s.id),
      t0_ns: String(t0),
      t1_ns: String(t1),
    })
  ).reply;
  const perComponent = {};
  for (const [i, reading] of read.readings.entries()) {
    const [component] = mine[i].name.split("/");
    const rate = (reading.summary?.count ?? 0) / 5;
    perComponent[component] = Math.max(perComponent[component] ?? 0, rate);
  }
  result.readings_per_second = perComponent;

  // The machine's clock against this one's: clock1 says the machine's time, and the
  // engine times each reading halfway between asking and hearing back.
  const clock = mine.find((s) => s.name === "clock1/unix_ms");
  if (clock) {
    const latest = (
      await ask({
        type: "read",
        signals: [clock.id],
        t0_ns: String(t0),
        t1_ns: String(nowNs()),
      })
    ).reply.readings[0].at_end;
    result.machine_clock_ahead_ms =
      Math.round(
        (latest.value - Number(BigInt(latest.t_ns) / 1_000_000n)) * 10,
      ) / 10;
  }
}

// Pictures, live: each asked for once the one before has come.
if (measuring("pictures")) {
  const ages = [];
  let after = "0";
  let bytes = 0;
  const until = Date.now() + 10_000;
  let count = 0;
  const failed = [];
  while (Date.now() < until) {
    const { reply, arrived } = await ask({
      type: "image",
      component: "clockcam",
      after_ns: after,
    });
    if (reply.type === "error") {
      failed.push(reply.message);
      await sleep(1000);
      continue;
    }
    after = String(reply.t_ns);
    bytes += reply.bytes;
    count += 1;
    ages.push(arrived - Number(reply.t_ns / 1_000_000n));
  }
  result.pictures = {
    per_second: count / 10,
    age_on_arrival_ms_p50: pct(ages, 50),
    age_on_arrival_ms_p95: pct(ages, 95),
    kb_each: Math.round(bytes / Math.max(1, count) / 1024),
    failed,
  };
}

// Point clouds, as the Scene asks for them: one after another.
if (measuring("clouds")) {
  const times = [];
  const failed = [];
  let bytes = 0;
  const until = Date.now() + 10_000;
  while (Date.now() < until) {
    const asked = Date.now();
    const { reply, arrived } = await ask({
      type: "cloud",
      component: "overhead",
      points: 200_000,
    });
    if (reply.type === "error") {
      failed.push(reply.message);
      continue;
    }
    bytes += reply.bytes;
    times.push(arrived - asked);
  }
  result.clouds = {
    per_second: times.length / 10,
    round_trip_ms_p50: pct(times, 50),
    round_trip_ms_p95: pct(times, 95),
    kb_each: Math.round(bytes / Math.max(1, times.length) / 1024),
    failed,
  };
}

// Stop: set the motor going, then stop everything. The sampler times the motor's power
// on the machine, so the first reading of no power says when the stop arrived there.
if (measuring("stop")) {
  const answered = [];
  const reached = [];
  const stopFailed = [];
  const power = mine.find((s) => s.name === "motor1/power");
  for (let i = 0; i < 10; i++) {
    await ask({
      type: "control",
      component: "motor1",
      command: { do: "motor_power", power: 0.5 },
    });
    await sleep(500);
    const asked = Date.now();
    const { reply, arrived } = await ask({ type: "stop" });
    if (reply.type !== "stopped") {
      stopFailed.push(reply.message);
      continue;
    }
    answered.push(arrived - asked);
    if (power) {
      await sleep(1500);
      const from = BigInt(asked - 200) * 1_000_000n;
      const frame = (
        await ask({
          type: "read",
          signals: [power.id],
          t0_ns: String(from),
          t1_ns: String(from + 1_000_000_000n),
        })
      ).reply.readings[0];
      // Narrow down to the first sample of no power after the stop was sent.
      let lo = BigInt(asked) * 1_000_000n;
      let hi = lo + 1_000_000_000n;
      for (let step = 0; step < 30 && hi - lo > 100_000n; step++) {
        const mid = (lo + hi) / 2n;
        const r = (
          await ask({
            type: "read",
            signals: [power.id],
            t0_ns: String(mid),
            t1_ns: String(mid),
          })
        ).reply.readings[0].at_end;
        if (r && r.value === 0) hi = mid;
        else lo = mid;
      }
      if (frame.summary) reached.push(Number(hi / 1_000_000n) - asked);
    }
    await sleep(300);
  }
  result.stop = {
    answered_ms_p50: pct(answered, 50),
    answered_ms_max: pct(answered, 100),
    reached_machine_ms_p50: pct(reached, 50),
    reached_machine_ms_max: pct(reached, 100),
    failed: stopFailed,
  };
}

/**
 * When the motor's power, as the sampler read it on the machine, first became `value`
 * after `asked` (ms since 1970, this computer's clock): how long the command took to
 * reach the machine. Null when it never did within a second.
 */
async function reachedAt(power, asked, value) {
  let lo = BigInt(asked) * 1_000_000n;
  let hi = lo + 1_000_000_000n;
  const last = (
    await ask({
      type: "read",
      signals: [power.id],
      t0_ns: String(hi),
      t1_ns: String(hi),
    })
  ).reply.readings[0].at_end;
  if (!last || last.value !== value) return null;
  for (let step = 0; step < 30 && hi - lo > 100_000n; step++) {
    const mid = (lo + hi) / 2n;
    const r = (
      await ask({
        type: "read",
        signals: [power.id],
        t0_ns: String(mid),
        t1_ns: String(mid),
      })
    ).reply.readings[0].at_end;
    if (r && r.value === value) hi = mid;
    else lo = mid;
  }
  return Number(hi / 1_000_000n) - asked;
}

/** Sets motor1's power ten times, a second apart, and says how each went. */
async function powerCommands() {
  const answered = [];
  const reached = [];
  const failed = [];
  const power = mine.find((s) => s.name === "motor1/power");
  for (let i = 0; i < 10; i++) {
    const value = i % 2 === 0 ? 0.3 : 0;
    const asked = Date.now();
    const { reply, arrived } = await ask({
      type: "control",
      component: "motor1",
      command: { do: "motor_power", power: value },
    });
    if (reply.type === "error") {
      failed.push(reply.message);
    } else {
      answered.push(arrived - asked);
      if (power) {
        await sleep(1200);
        const took = await reachedAt(power, asked, value);
        if (took !== null) reached.push(took);
      }
    }
    await sleep(Math.max(0, asked + 2000 - Date.now()));
  }
  await ask({ type: "stop" });
  return {
    answered_ms_p50: pct(answered, 50),
    answered_ms_max: pct(answered, 100),
    reached_machine_ms_p50: pct(reached, 50),
    reached_machine_ms_max: pct(reached, 100),
    failed,
  };
}

// Commands: a motor's power set, with nothing else asked for, and again while point
// clouds are asked for one after another, as the Scene does, filling the link.
if (measuring("commands")) {
  result.commands_alone = await powerCommands();
  let clouding = true;
  let clouds = 0;
  const cloudFailed = [];
  const stream = (async () => {
    while (clouding) {
      const { reply } = await ask({
        type: "cloud",
        component: "overhead",
        points: 200_000,
      });
      if (reply.type === "error") cloudFailed.push(reply.message);
      else clouds += 1;
    }
  })();
  // Well into the first cloud.
  await sleep(1500);
  result.commands_under_clouds = {
    ...(await powerCommands()),
    clouds,
    clouds_failed: cloudFailed.length,
  };
  clouding = false;
  await stream;
}

/** The bytes the robot has sent and received on its interface, read inside it. */
async function robotBytes() {
  const { execFileSync } = await import("node:child_process");
  const read = (what) =>
    Number(
      execFileSync("docker", [
        "exec",
        container,
        "cat",
        `/sys/class/net/eth0/statistics/${what}`,
      ]).toString(),
    );
  return { sent: read("tx_bytes"), received: read("rx_bytes"), at: Date.now() };
}

/** The robot's bytes a second, in kilobytes, over `ms` while `meanwhile` runs. */
async function bytesOver(ms, meanwhile = async () => {}) {
  let going = true;
  const running = (async () => {
    while (going) await meanwhile();
  })();
  // A moment for whatever was going before to end, and what is asked for to start.
  await sleep(2000);
  const before = await robotBytes();
  await sleep(ms);
  const after = await robotBytes();
  going = false;
  await running;
  const seconds = (after.at - before.at) / 1000;
  return {
    sent_kb_per_second: Math.round((after.sent - before.sent) / seconds / 1024),
    received_kb_per_second: Math.round(
      (after.received - before.received) / seconds / 1024,
    ),
  };
}

// The bytes a second over the link with nothing shown, and with one camera shown live.
if (measuring("bytes")) {
  if (!container) throw new Error("bytes needs CONTAINER");
  result.bytes_nothing_shown = await bytesOver(10_000, () => sleep(100));
  let after = "0";
  result.bytes_one_camera_shown = await bytesOver(10_000, async () => {
    const { reply } = await ask({
      type: "image",
      component: "clockcam",
      after_ns: after,
    });
    if (reply.type === "error") await sleep(1000);
    else after = String(reply.t_ns);
  });
  result.bytes_nothing_shown_after = await bytesOver(10_000, () => sleep(100));
}

watching = false;
await watcher;
result.lost = lost;

await ask({ type: "disconnect" });
console.log(JSON.stringify(result, null, 2));
socket.close();
