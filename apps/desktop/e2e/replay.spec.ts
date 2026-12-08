import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { dots, marker, removal, draw as sendDraw } from "./draw-calls";
import { sceneAt } from "./helpers";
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
const PAGE = "/?port=4793&token=replay&viam=1";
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

/** Sends a draw call to this engine's port, as a program on this computer does. */
const draw = (method: string, body: Uint8Array) =>
  sendDraw(REPLAY_DRAW_PORT, method, body);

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

/** Scrubs the Scene's strip of time to the moment `tNs`. */
const pointAt = sceneAt;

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

  // A recording's arm cannot be moved: no move mode is offered, and E does nothing.
  await page
    .getByTestId("scene-frames")
    .getByRole("treeitem", { name: "arm1", exact: true })
    .click();
  await page.getByTestId("scene-view").focus();
  await page.keyboard.press("t");
  await expect(page.getByTestId("scene")).toHaveAttribute(
    "data-tool",
    "translate",
  );
  await expect(page.getByTestId("scene-move-arm")).toHaveCount(0);
  await page.keyboard.press("e");
  await expect(page.getByTestId("scene")).not.toHaveAttribute("data-move", /./);
  await expect(page.getByTestId("move-goal")).toHaveCount(0);
});
