import { request as httpRequest } from "node:http";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { traceView } from "./helpers";
import { McpAgent } from "./mcp-agent";
import { REPLAY_DRAW_PORT, REPLAY_SOCKET } from "./replay-engine";

/**
 * Plans and drawings played back: a recording made while an agent planned a move, the
 * operator planned and ran one, and a program drew, moved and took away things, then
 * played back in the Scene at two moments. Through an engine these tests have to
 * themselves (`?port=4793&token=replay`), which records into a folder of its own,
 * serves agents on a socket of its own and takes draw calls on 13031, and a real
 * viam-server with a fake UR5e (`fixtures/replay-machine.json`) on 18107.
 */

const ENGINE = { url: "ws://127.0.0.1:4793", token: "replay" };
const PAGE = "/?port=4793&token=replay";
const MACHINE = "localhost:18107";

/** Where the arm starts, in degrees: bent, away from its singularities. */
const BENT = [0, -68.75, 80.21, -103.13, -89.95, 0];

test.describe.configure({ mode: "serial" });

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

test.afterAll(async () => {
  await engine(async (link) => {
    await link.clearDrawings();
    await link.disconnectMachine();
  });
});

// Draw calls, written out as protobuf as Viam's client sends them.

function varint(n: number): number[] {
  const out: number[] = [];
  let rest = n;
  while (rest >= 0x80) {
    out.push((rest & 0x7f) | 0x80);
    rest = Math.floor(rest / 128);
  }
  out.push(rest);
  return out;
}

/** Field `field` holding `bytes`, length-delimited. */
function field(number: number, bytes: Uint8Array | number[]): number[] {
  return [(number << 3) | 2, ...varint(bytes.length), ...bytes];
}

const text = (words: string) => new TextEncoder().encode(words);

/** `PoseInFrame { reference_frame: "world", pose: Pose { x } }`. */
function atX(x: number): number[] {
  const pose = new Uint8Array(9);
  pose[0] = 0x09;
  new DataView(pose.buffer).setFloat64(1, x, true);
  return [...field(1, text("world")), ...field(2, pose)];
}

/** `AddEntityRequest` of a frame called `name`, with id `[id; 16]`, at `x` mm. */
function marker(name: string, id: number, x: number): Uint8Array {
  const transform = [
    ...field(1, text(name)),
    ...field(2, atX(x)),
    ...field(4, new Array(16).fill(id)),
  ];
  return new Uint8Array(field(1, transform));
}

/** `AddEntityRequest` of a drawing called `name`, with id `[id; 16]`, of `count` points. */
function dots(name: string, id: number, count: number): Uint8Array {
  const positions = new Uint8Array(count * 12);
  const view = new DataView(positions.buffer);
  for (let i = 0; i < count; i++) {
    view.setFloat32(i * 12, 300 + i * 50, true);
    view.setFloat32(i * 12 + 4, 300, true);
    view.setFloat32(i * 12 + 8, 100, true);
  }
  const drawing = [
    ...field(1, text(name)),
    ...field(3, field(5, field(1, positions))),
    ...field(4, new Array(16).fill(id)),
  ];
  return new Uint8Array(field(2, drawing));
}

/** `RemoveEntityRequest { uuid: [id; 16] }`. */
const removal = (id: number) =>
  new Uint8Array(field(1, new Array(16).fill(id)));

/** Sends a draw call as a program on this computer does, and checks it was taken. */
function draw(method: string, body: Uint8Array): Promise<void> {
  return new Promise((resolve, reject) => {
    const call = httpRequest(
      {
        host: "127.0.0.1",
        port: REPLAY_DRAW_PORT,
        method: "POST",
        path: `/draw.v1.DrawService/${method}`,
        headers: {
          Host: `localhost:${REPLAY_DRAW_PORT}`,
          "Content-Type": "application/proto",
          "Content-Length": body.length,
        },
      },
      (answer) => {
        answer.resume();
        answer.on("end", () =>
          answer.statusCode === 200
            ? resolve()
            : reject(new Error(`${method} answered ${answer.statusCode}`)),
        );
      },
    );
    call.on("error", reject);
    call.end(body);
  });
}

/** The arm's end now, as numbers an agent or the operator would type. */
async function endNow(): Promise<Record<string, number>> {
  return engine(async (link) => {
    const catalog = await link.catalog();
    const names = ["x", "y", "z", "o_x", "o_y", "o_z", "theta"];
    const ids = names.map(
      (name) =>
        catalog.signals.find(
          (s) => s.source === MACHINE && s.name === `arm1/end/${name}`,
        )?.id,
    );
    const latest = catalog.latestNs;
    if (ids.some((id) => id === undefined) || latest === null)
      throw new Error("the arm's end is not read yet");
    const readings = await link.read({
      signals: ids as number[],
      t0Ns: latest,
      t1Ns: latest,
    });
    return Object.fromEntries(
      names.map((name, i) => [
        name,
        readings.find((r) => r.signalId === ids[i])?.atEnd?.value ?? Number.NaN,
      ]),
    );
  });
}

const nowNs = () => BigInt(Date.now()) * 1_000_000n;
const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));

const panel = (page: Page) => page.getByTestId("plan-panel");
const drawnRow = (page: Page, name: string) =>
  page.getByTestId("scene-drawn").locator(`[data-name="${name}"]`);
const scenePage = (page: Page) =>
  page
    .getByRole("navigation", { name: "Places" })
    .getByRole("link", { name: "Scene", exact: true });

/** Puts the plots' pointer on the moment `tNs`, which the Scene then shows. */
async function pointAt(page: Page, tNs: bigint) {
  const moment = page.getByTestId("scene-moment");
  const view = await traceView(page).boundingBox();
  if (!view) throw new Error("no plots");
  const timeAt = async (x: number) => {
    await page.mouse.move(view.x + x, view.y + view.height / 2);
    await expect(moment).not.toHaveAttribute("data-t-ns", "");
    return BigInt((await moment.getAttribute("data-t-ns")) ?? "0");
  };
  const left = await timeAt(2);
  const right = await timeAt(view.width - 2);
  const x = 2 + (Number(tNs - left) / Number(right - left)) * (view.width - 4);
  await page.mouse.move(view.x + x, view.y + view.height / 2);
}

test("plays back the plans and drawings as they stood at each moment", async ({
  page,
}) => {
  test.setTimeout(180_000);
  await engine(async (link) => {
    await link.clearDrawings();
    const now = await link.machine();
    if (now.address !== MACHINE || now.state !== "connected")
      await link.connectMachine(MACHINE);
    await expect
      .poll(async () => (await link.machine()).state, { timeout: 30_000 })
      .toBe("connected");
    await link.control("arm1", { do: "arm_joints", positions: BENT });
  });
  await expect
    .poll(async () => (await endNow().catch(() => null)) !== null, {
      timeout: 15_000,
    })
    .toBe(true);
  await page.goto(`${PAGE}#/scene`);
  await expect(page.getByTestId("scene")).toBeVisible({ timeout: 30_000 });

  const recordings = page.getByTestId("recordings");
  await recordings.click();
  await page.getByLabel("Name of the recording").fill("replay run");
  await page.getByRole("button", { name: "Record", exact: true }).click();
  await expect(recordings).toHaveAttribute("data-recording", "named");

  // First: a program draws a marker and three dots, and an agent plans a move.
  await draw("AddEntity", marker("marker", 1, 100));
  await draw("AddEntity", dots("dots", 2, 3));
  await pause(300);
  const end = await endNow();
  const agent = await McpAgent.connect(REPLAY_SOCKET);
  let agentPlan: number;
  try {
    const planned = await agent.call("plan", {
      component: "arm1",
      ...end,
      y: end.y + 150,
    });
    agentPlan = Number(planned.structuredContent?.plan ?? Number.NaN);
    expect(agentPlan, JSON.stringify(planned)).not.toBeNaN();
  } finally {
    agent.close();
  }
  await pause(1500);
  const first = nowNs();
  await pause(1500);

  // Then: the marker moves, the dots are taken away, and the operator plans and runs.
  await draw("AddEntity", marker("marker", 1, 400));
  await draw("RemoveEntity", removal(2));
  const ownPlan = await engine(async (link) => {
    const plan = await link.plan("arm1", {
      frame: null,
      pose: {
        x: end.x,
        y: end.y,
        z: end.z - 100,
        o_x: end.o_x,
        o_y: end.o_y,
        o_z: end.o_z,
        theta: end.theta,
      },
    });
    await link.runPlan(plan.plan);
    return plan.plan;
  });
  await pause(1500);
  const second = nowNs();
  await pause(1500);
  await page.getByRole("button", { name: "End recording" }).click();
  await expect(recordings).not.toHaveAttribute("data-recording", "named");
  // Live, nothing drawn and no plan, so only the recording can show them.
  await engine((link) => link.clearDrawings());

  await page
    .getByRole("button", { name: "Play back replay run" })
    .first()
    .click();
  await expect(page.getByTestId("playback")).toContainText("Playing back");
  await scenePage(page).click();
  await expect(page.getByTestId("scene-frames")).toContainText("arm1", {
    timeout: 30_000,
  });

  // At the first moment: the agent's plan, not run, and the marker and the dots.
  await pointAt(page, first);
  await expect(panel(page)).toHaveAttribute("data-plan", String(agentPlan));
  await expect(panel(page)).toHaveAttribute("data-recorded", "true");
  await expect(panel(page)).toContainText(`Recorded plan ${agentPlan}`);
  await expect(panel(page)).toContainText("asked by Test agent");
  await expect(page.getByTestId("plan-recorded")).toContainText(
    "Not run by this moment.",
  );
  await expect(drawnRow(page, "marker")).toHaveAttribute(
    "data-world",
    "100.0 0.0 0.0",
  );
  await expect(drawnRow(page, "dots")).toHaveAttribute("data-shown", "3");
  // Nothing recorded can be run or cleared.
  await expect(page.getByTestId("plan-run")).toHaveCount(0);
  await expect(page.getByTestId("scene-drawn-clear")).toHaveCount(0);
  await page.screenshot({ path: "test-results/replay-first-moment.png" });

  // At the second: the operator's plan, run to its end, the marker moved, no dots.
  await pointAt(page, second);
  await expect(panel(page)).toHaveAttribute("data-plan", String(ownPlan));
  await expect(panel(page)).toContainText("asked by the operator");
  await expect(page.getByTestId("plan-recorded")).toContainText(/Ran at \d/);
  await expect(drawnRow(page, "marker")).toHaveAttribute(
    "data-world",
    "400.0 0.0 0.0",
  );
  await expect(drawnRow(page, "dots")).toHaveCount(0);
  await expect(page.getByTestId("plan-run")).toHaveCount(0);
  await page.screenshot({ path: "test-results/replay-second-moment.png" });
});
