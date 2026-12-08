import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { fixed } from "../src/lib/scene/pose-text";
import { McpAgent, said, type ToolResult } from "./mcp-agent";
import { MOTION_AGENT_SOCKET } from "./motion-socket";

/**
 * A move of an arm planned and shown before it runs: an agent's, put to the operator
 * with its plan, and the operator's own, typed as numbers in the Scene. Against real
 * viam-servers with a fake UR5e, through an engine these tests have to themselves, as
 * they move its arm and leave moves waiting for the operator. One machine has a shelf
 * out of the arm's way (`fixtures/motion-machine.json`); the other a crate around the
 * arm's end where it starts, at zero (`fixtures/motion-crate-machine.json`). The tests
 * of obstacles a world state store holds start a viam-server of their own on 18106,
 * with Disrupt's module, whose configuration they change to put a slab in the arm's
 * way or a store that never answers.
 */

const ENGINE = { url: "ws://127.0.0.1:4791", token: "motion" };
const PAGE = "/?port=4791&token=motion&viam=1";
const MACHINE = "localhost:18104";
const CRATE_MACHINE = "localhost:18105";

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

/** The newest value of each of the arm's signals named, read from `machine`. */
async function readArm(machine: string, names: string[]): Promise<number[]> {
  return engine(async (link) => {
    const catalog = await link.catalog();
    const ids = names.map(
      (name) =>
        catalog.signals.find(
          (s) => s.source === machine && s.name === `arm1/${name}`,
        )?.id,
    );
    const latest = catalog.latestNs;
    if (ids.some((id) => id === undefined) || latest === null) return [];
    const readings = await link.read({
      signals: ids as number[],
      t0Ns: latest,
      t1Ns: latest,
    });
    return ids.map(
      (id) =>
        readings.find((r) => r.signalId === id)?.atEnd?.value ?? Number.NaN,
    );
  });
}

const JOINTS = [0, 1, 2, 3, 4, 5].map((i) => `joint${i}`);
const END = ["x", "y", "z", "o_x", "o_y", "o_z", "theta"].map(
  (name) => `end/${name}`,
);

const close = (a: number[], b: number[], within = 1e-6) =>
  a.length === b.length &&
  a.every((v, i) => Math.abs(v - (b[i] ?? 0)) <= within);

/**
 * Connects the engine to `machine`, unless it is already, and puts its arm at
 * `joints`, waiting until it is read there. Connecting again would forget the plans
 * made on the connection before.
 */
async function armAt(machine: string, joints: number[]) {
  await engine(async (link) => {
    const now = await link.machine();
    if (now.address !== machine || now.state !== "connected")
      await link.connectMachine(machine);
    await expect
      .poll(async () => (await link.machine()).state, { timeout: 30_000 })
      .toBe("connected");
    // With a module to start, viam-server answers before it has made every part.
    await expect
      .poll(
        async () =>
          (await link.machine()).resources.some((r) => r.name === "arm1"),
        { timeout: 30_000 },
      )
      .toBe(true);
    await link.control("arm1", { do: "arm_joints", positions: joints });
  });
  await expect
    .poll(async () => close(await readArm(machine, JOINTS), joints), {
      timeout: 15_000,
    })
    .toBe(true);
  // The end's signals are read with the joints, but not in the same instant.
  await expect
    .poll(async () => (await readArm(machine, END)).length, { timeout: 5_000 })
    .toBe(END.length);
}

/** The arm's end now, 200 mm further along y, as a pose an agent writes. */
async function along(machine: string, dy: number) {
  await new Promise((resolve) => setTimeout(resolve, 200));
  const [x, y, z, o_x, o_y, o_z, theta] = await readArm(machine, END);
  return { x, y: (y ?? 0) + dy, z, o_x, o_y, o_z, theta };
}

const panel = (page: Page) => page.getByTestId("plan-panel");

async function openScene(page: Page) {
  await page.goto(`${PAGE}#/scene`);
  // three.js is fetched the first time the page is shown, which takes a while on a
  // busy computer.
  await expect(page.getByTestId("scene")).toBeVisible({ timeout: 30_000 });
  await expect(page.getByTestId("scene-frames")).toContainText("arm1", {
    timeout: 30_000,
  });
}

test.beforeEach(async () => {
  await engine((link) => link.setRule("move", "ask"));
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine());
});

test("an agent's arm move shows its plan, and runs only once allowed", async ({
  page,
}) => {
  await armAt(MACHINE, BENT);
  const goal = await along(MACHINE, 200);
  await openScene(page);
  const agent = await McpAgent.connect(MOTION_AGENT_SOCKET);
  try {
    const moving: Promise<ToolResult> = agent.call("control", {
      component: "arm1",
      command: { do: "arm_pose", ...goal },
    });

    // The request carries the plan, and the Scene draws it.
    const request = page.getByTestId("agent-request");
    await expect(request).toBeVisible({ timeout: 15_000 });
    await expect(request.getByTestId("agent-request-plan")).toContainText(
      /Plan \d+: \d+ steps?, end moves [\d.]+ mm/,
    );
    await expect(panel(page)).toContainText("asked by Test agent");
    const number = Number(await panel(page).getAttribute("data-plan"));
    await expect(page.locator('[data-layer="planned-motion"]')).toHaveAttribute(
      "data-plan",
      String(number),
    );

    // Stepping back to the start shows the arm where it stands.
    await page.getByTestId("plan-scrub").focus();
    await page.keyboard.press("Home");
    await expect(page.getByTestId("plan-step")).toHaveText(
      /Shown at step 1 of \d+/,
    );
    await expect(
      page
        .getByTestId("plan-joints")
        .locator('[data-row="here"] [data-joint="1"]'),
    ).toHaveText(`${fixed(BENT[1] ?? 0, 2)}°`);
    await page.keyboard.press("End");
    await page.screenshot({ path: "test-results/motion-agent-plan.png" });

    // Nothing has moved while the operator looks.
    expect(close(await readArm(MACHINE, JOINTS), BENT)).toBe(true);
    const plan = await engine((link) => link.planned(number));

    await request.getByRole("button", { name: "Allow" }).click();
    const result = await moving;

    expect(result.isError ?? false, said(result)).toBe(false);
    const last = plan.steps.at(-1) ?? [];
    await expect
      .poll(async () => close(await readArm(MACHINE, JOINTS), last, 1e-6), {
        timeout: 15_000,
      })
      .toBe(true);
    await expect(panel(page)).toBeHidden();
  } finally {
    agent.close();
  }
});

test("an agent's move refused leaves the arm where it is", async ({ page }) => {
  await armAt(MACHINE, BENT);
  const goal = await along(MACHINE, 200);
  await openScene(page);
  const agent = await McpAgent.connect(MOTION_AGENT_SOCKET);
  try {
    const moving = agent.call("control", {
      component: "arm1",
      command: { do: "arm_pose", ...goal },
    });
    const request = page.getByTestId("agent-request");
    await expect(request.getByTestId("agent-request-plan")).toBeVisible({
      timeout: 15_000,
    });

    await request.getByRole("button", { name: "Refuse" }).click();

    expect(said(await moving)).toBe("Not done: the operator refused.");
    await page.waitForTimeout(300);
    expect(close(await readArm(MACHINE, JOINTS), BENT)).toBe(true);
  } finally {
    agent.close();
  }
});

/** Opens the goal form, moves the goal along `field` by `by`, and plans it. */
async function planAlong(page: Page, field: string, by: number) {
  await page.getByTestId("plan-a-move").click();
  const input = page.getByLabel(field, { exact: true });
  const start = Number((await input.inputValue()).replace("−", "-"));
  await input.fill(String(start + by));
  await page
    .getByTestId("plan-form")
    .getByRole("button", { name: "Plan", exact: true })
    .click();
  await expect(panel(page)).toBeVisible({ timeout: 15_000 });
}

test("the operator plans a move typed as numbers, and runs it", async ({
  page,
}) => {
  await armAt(MACHINE, BENT);
  await openScene(page);

  await planAlong(page, "y", 200);

  await expect(panel(page)).not.toContainText("asked by");
  await expect(page.getByTestId("plan-line")).toContainText(/end moves/);
  const number = Number(await panel(page).getAttribute("data-plan"));
  const plan = await engine((link) => link.planned(number));
  expect(close(await readArm(MACHINE, JOINTS), BENT)).toBe(true);
  await page.screenshot({ path: "test-results/motion-own-plan.png" });

  // The first run on the machine since the page opened asks first, saying its limit.
  await page.getByTestId("plan-run").click();
  await expect(page.getByTestId("plan-confirm")).toContainText("10 °/s");
  expect(close(await readArm(MACHINE, JOINTS), BENT)).toBe(true);
  await page.getByTestId("plan-run").click();

  await expect(panel(page)).toBeHidden({ timeout: 15_000 });
  const last = plan.steps.at(-1) ?? [];
  await expect
    .poll(async () => close(await readArm(MACHINE, JOINTS), last), {
      timeout: 15_000,
    })
    .toBe(true);
});

test("a plan is not run once the arm has moved, and says how far", async ({
  page,
}) => {
  await armAt(MACHINE, BENT);
  await openScene(page);
  await planAlong(page, "y", 200);
  const moved = [...BENT];
  moved[0] = (moved[0] ?? 0) + 3;
  await armAt(MACHINE, moved);

  // Once to be asked, as the first run on the machine since the page opened, once to run.
  await page.getByTestId("plan-run").click();
  await page.getByTestId("plan-run").click();

  await expect(page.getByTestId("plan-outcome")).toHaveText(
    "Arm1 has moved since the plan was made: its joint 0 is 3.00 deg from where the plan starts.",
  );
  expect(close(await readArm(MACHINE, JOINTS), moved)).toBe(true);
});

test("a plan says what the arm already touches where it starts", async ({
  page,
}) => {
  await armAt(CRATE_MACHINE, [0, 0, 0, 0, 0, 0]);
  await openScene(page);

  await planAlong(page, "z", 300);

  await expect(page.getByTestId("plan-touching")).toContainText(
    "Already touches crate (",
  );
  await expect(page.getByTestId("plan-touching")).toContainText("ee_link");
  await page.screenshot({ path: "test-results/motion-touching.png" });
});

test.describe("obstacles a world state store holds", () => {
  // A viam-server of these tests' own, with Disrupt's module, whose world state store
  // (`disrupt:sim:obstacles`) holds still whatever its configuration gives it.
  const PORT = 18106;
  const ADDRESS = `localhost:${PORT}`;
  const ROOT = path.resolve(__dirname, "../../..");
  const MODULE = path.join(ROOT, "target/robot-module/disrupt-robot-motion");
  /** Where the table frame is in the world; it is turned a quarter about z. */
  const TABLE = [-400, -500, 30];
  let viamServer: ChildProcess | null = null;
  let configFile = "";

  /** Saves the machine's configuration with `services`, which viam-server applies. */
  function configure(services: object[]) {
    writeFileSync(
      configFile,
      JSON.stringify(
        {
          network: { bind_address: ADDRESS },
          modules: [
            { type: "local", name: "disrupt", executable_path: MODULE },
          ],
          components: [
            {
              name: "arm1",
              api: "rdk:component:arm",
              model: "rdk:builtin:fake",
              attributes: { "arm-model": "ur5e" },
              frame: { parent: "world" },
            },
            {
              name: "table",
              api: "rdk:component:generic",
              model: "rdk:builtin:fake",
              frame: {
                parent: "world",
                translation: { x: TABLE[0], y: TABLE[1], z: TABLE[2] },
                orientation: {
                  type: "ov_degrees",
                  value: { x: 0, y: 0, z: 1, th: 90 },
                },
              },
            },
          ],
          services,
        },
        null,
        2,
      ),
    );
  }

  const store = (name: string, obstacles: object[], silent = false) => ({
    name,
    api: "rdk:service:world_state_store",
    model: "disrupt:sim:obstacles",
    attributes: { obstacles, silent },
  });

  /**
   * A slab 300 mm along x, 160 along y and 40 thick, 100 mm below the arm's end,
   * across its straight way 300 mm down, and clear of the arm where it starts and at
   * the goal: an obstacle the arm already touches is ignored for the parts touching
   * it. It is held in the turned table's frame, where the world's (x, y) is (y, -x)
   * from the table, and its shape is set 400 mm off its place, so it lands there only
   * if the planner is given both.
   */
  function slabUnder(end: { x: number; y: number; z: number }) {
    const [dx, dy, dz] = [
      end.x - (TABLE[0] ?? 0),
      end.y - 20 - (TABLE[1] ?? 0),
      end.z - 100 - (TABLE[2] ?? 0),
    ];
    return {
      name: "slab",
      parent: "table",
      translation: { x: dy, y: -dx + 400, z: dz },
      geometry: {
        type: "box",
        x: 160,
        y: 300,
        z: 40,
        translation: { x: 0, y: -400, z: 0 },
      },
    };
  }

  test.beforeAll(async () => {
    execFileSync("go", ["build", "-o", MODULE, "."], {
      cwd: path.join(ROOT, "modules/robot"),
      stdio: "inherit",
    });
    configFile = path.join(
      mkdtempSync(path.join(tmpdir(), "disrupt-e2e-obstacles-")),
      "viam.json",
    );
    configure([]);
    viamServer = spawn("viam-server", ["-config", configFile], {
      stdio: "ignore",
    });
    await expect.poll(() => listening(PORT), { timeout: 30_000 }).toBe(true);
  });

  test.afterAll(async () => {
    const running = viamServer;
    if (!running || running.exitCode !== null) return;
    // Gone before the next run starts another on the same port.
    const exited = new Promise((resolve) => running.once("exit", resolve));
    running.kill("SIGTERM");
    await exited;
  });

  test("a plan goes around a slab a world state store holds", async ({
    page,
  }) => {
    test.setTimeout(120_000);
    await armAt(ADDRESS, BENT);
    await openScene(page);
    const start = await along(ADDRESS, 0);
    const goal = { ...start, z: start.z - 300 };
    // With nothing in the way, the end goes straight there.
    const straight = await engine((link) =>
      link.plan("arm1", { frame: "world", pose: goal }),
    );
    expect(straight.steps).toHaveLength(2);

    configure([store("seen", [slabUnder(start)])]);
    await expect(page.getByTestId("scene-layer-line")).toHaveText(
      "1 obstacle reported by seen",
      { timeout: 30_000 },
    );
    await planAlong(page, "z", -300);

    const number = Number(await panel(page).getAttribute("data-plan"));
    const plan = await engine((link) => link.planned(number));
    expect(plan.steps.length).toBeGreaterThan(2);
    expect(plan.pathMm).toBeGreaterThan(straight.pathMm);
    expect(plan.touching).toEqual([]);
    await expect(page.getByTestId("plan-touching")).toBeHidden();
    await expect(page.getByTestId("plan-line")).toContainText(
      `${plan.steps.length} steps`,
    );
    await page.screenshot({ path: "test-results/motion-around-a-slab.png" });
    expect(close(await readArm(ADDRESS, JOINTS), BENT)).toBe(true);
  });

  test("a world state store that does not answer stops a plan, named", async ({
    page,
  }) => {
    test.setTimeout(120_000);
    await armAt(ADDRESS, BENT);
    const goal = await along(ADDRESS, 300);
    configure([store("seen", []), store("hung", [], true)]);
    // Until viam-server has made the silent store, plans are still made.
    await expect
      .poll(
        () =>
          engine((link) => link.plan("arm1", { frame: "world", pose: goal }))
            .then(() => "planned")
            .catch((error: unknown) => String(error)),
        { timeout: 60_000 },
      )
      .toContain("hung");
    await openScene(page);

    await page.getByTestId("plan-a-move").click();
    await page
      .getByTestId("plan-form")
      .getByRole("button", { name: "Plan", exact: true })
      .click();

    await expect(page.getByTestId("plan-problem")).toContainText(
      "world state store hung did not answer",
      { timeout: 30_000 },
    );
    await expect(page.getByTestId("plan-problem")).toContainText(
      "nothing was planned",
    );
    await expect(panel(page)).toBeHidden();
    await page.screenshot({ path: "test-results/motion-silent-store.png" });
  });
});

/** Whether anything answers on `port` on this computer. */
function listening(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const socket = createConnection({ host: "127.0.0.1", port });
    socket.once("connect", () => {
      socket.destroy();
      resolve(true);
    });
    socket.once("error", () => resolve(false));
  });
}
