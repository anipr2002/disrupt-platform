import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";

/**
 * A humanoid whose arms' driver ignores the speed limit, whose body refuses every move
 * and whose modes can drop it: Disrupt's simulated G1 (`modules/robot/simhumanoid`),
 * which behaves as the Unitree G1 does under its community driver, run by an engine of
 * its own (`?port=4807&token=humanoid`) from a configuration file on 18129, so the
 * engine can read each component's model.
 *
 * Joint speeds are read off the machine: the simulated arm keeps where its joints were
 * every 2 ms and says the fastest any went over 100 ms.
 */

const ENGINE = { url: "ws://127.0.0.1:4807", token: "humanoid" };
const PAGE = "/?port=4807&token=humanoid&viam=1";
const PORT = 18129;
const ROOT = path.resolve(__dirname, "../../..");
const MODULE = path.join(ROOT, "target/robot-module/disrupt-robot-humanoid");
const FILE = path.join(
  mkdtempSync(path.join(tmpdir(), "disrupt-e2e-humanoid-")),
  "machine.json",
);
/** The machine's speed limit, which every machine starts at. */
const LIMIT = 10;
const ELBOW = "Joint 3";

test.describe.configure({ mode: "serial" });

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

test.beforeAll(async () => {
  test.setTimeout(240_000);
  execFileSync("go", ["build", "-o", MODULE, "."], {
    cwd: path.join(ROOT, "modules/robot"),
    stdio: "inherit",
  });
  writeFileSync(
    FILE,
    JSON.stringify(
      {
        network: { bind_address: `localhost:${PORT}` },
        modules: [{ type: "local", name: "disrupt", executable_path: MODULE }],
        components: [
          {
            name: "body",
            api: "rdk:component:arm",
            model: "disrupt:sim:humanoid-body",
            frame: {
              parent: "world",
              translation: { x: 0, y: 0, z: 793 },
            },
          },
          {
            name: "left-arm",
            api: "rdk:component:arm",
            model: "disrupt:sim:humanoid-arm",
            attributes: { side: "left" },
            frame: { parent: "body" },
          },
          {
            name: "right-arm",
            api: "rdk:component:arm",
            model: "disrupt:sim:humanoid-arm",
            attributes: { side: "right" },
            frame: { parent: "body" },
          },
          {
            name: "mode",
            api: "rdk:component:switch",
            model: "disrupt:sim:humanoid-mode",
          },
          {
            name: "g1",
            api: "rdk:component:generic",
            model: "disrupt:sim:humanoid",
          },
        ],
      },
      null,
      2,
    ),
  );
  await engine(async (link) => {
    await link.runMachine(FILE);
    await expect
      .poll(
        async () => {
          const status = await link.machine();
          return status.resources.find((r) => r.name === "left-arm")?.pacing;
        },
        { timeout: 60_000 },
      )
      .toBe("paced");
  });
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine()).catch(() => {});
});

const machineButton = (page: Page) => page.getByTestId("machine");
const controls = (page: Page) => page.getByTestId("controls");
const said = (page: Page) => page.getByTestId("control-said");
const confirmation = (page: Page) => page.getByTestId("confirm-drop");

/** Opens the page and the controls of `component`, from the machine's popover. */
async function control(page: Page, component: string) {
  await page.goto(`${PAGE}#/timeline`);
  await machineButton(page).click();
  await page.getByRole("button", { name: `Control ${component}` }).click();
  await expect(controls(page)).toHaveAttribute("data-component", component);
}

/** The fastest any joint of `arm` went over 100 ms from `sinceMs`, in degrees a second. */
async function fastest(arm: string, sinceMs: number): Promise<number> {
  const reply = await engine((link) =>
    link.doCommand(arm, {
      fastest: { since_unix_ms: sinceMs, window_ms: 100 },
    }),
  );
  return reply.degs_per_sec as number;
}

/** Where `arm`'s joints are told to go, in degrees. */
async function setpoint(arm: string): Promise<number[]> {
  const reply = await engine((link) => link.doCommand(arm, { setpoint: true }));
  return reply.setpoint as number[];
}

async function modeNow(): Promise<string> {
  const reply = await engine((link) => link.doCommand("mode", { mode: true }));
  return reply.mode as string;
}

/** Types `degrees` for the elbow and asks for the move. */
async function moveElbow(page: Page, degrees: number) {
  const elbow = controls(page).getByRole("textbox", {
    name: ELBOW,
    exact: true,
  });
  await expect(elbow).toBeVisible({ timeout: 15_000 });
  await elbow.fill(String(degrees));
  await controls(page).getByRole("button", { name: "Move joints" }).click();
}

test("a jog of an arm whose driver ignores the limit goes no faster than it", async ({
  page,
}) => {
  await control(page, "left-arm");
  // Its driver would reach an end pose at any speed, so only joints are offered.
  await expect(
    controls(page).getByRole("group", { name: "What to do" }),
  ).toHaveCount(0);
  await expect(page.getByTestId("arm-note")).toContainText(
    "Disrupt sends each move in small steps",
  );

  const since = Date.now();
  await moveElbow(page, 20);
  await expect(said(page)).toContainText("MoveToJointPositions finished", {
    timeout: 15_000,
  });

  const speed = await fastest("left-arm", since);
  console.log(`a 20° jog at a ${LIMIT} °/s limit went at most ${speed} °/s`);
  expect(speed).toBeLessThanOrEqual(LIMIT * 1.02);
  expect(speed).toBeGreaterThan(LIMIT * 0.8);
  expect((await setpoint("left-arm"))[3]).toBeCloseTo(20, 6);
  await page.screenshot({ path: "test-results/humanoid-control-arm.png" });
});

test("Stop ends a paced jog and the arm holds where the last step left it", async ({
  page,
}) => {
  await control(page, "left-arm");
  await moveElbow(page, -40);
  await expect(said(page)).toContainText("Running MoveToJointPositions");
  await page.waitForTimeout(1500);

  await page.getByTitle(/^Stop everything that can move/).click();
  await expect(said(page)).toContainText("Stopped");

  const held = (await setpoint("left-arm"))[3] ?? Number.NaN;
  // Under way between 20° and -40°, not at its goal.
  expect(held).toBeLessThan(15);
  expect(held).toBeGreaterThan(-35);
  await page.waitForTimeout(400);
  const after = Date.now();
  await page.waitForTimeout(1000);
  expect((await setpoint("left-arm"))[3]).toBe(held);
  expect(await fastest("left-arm", after)).toBeLessThan(0.05);
});

test("the body only says where its joints are, and offers no move", async ({
  page,
}) => {
  await control(page, "body");
  await expect(page.getByTestId("arm-note")).toContainText(
    "Its driver refuses every move.",
  );
  await expect(
    controls(page).getByRole("button", { name: "Move joints" }),
  ).toHaveCount(0);
  await expect(
    controls(page).getByRole("button", { name: "Stop arm" }),
  ).toHaveCount(0);
});

test("damp is set only once the person confirms what it does", async ({
  page,
}) => {
  await control(page, "mode");
  const position = controls(page).getByRole("textbox", {
    name: "Position",
    exact: true,
  });
  await position.fill("1");
  await controls(page)
    .getByRole("button", { name: "Set", exact: true })
    .click();

  await expect(confirmation(page)).toContainText(
    "Damp makes every motor go limp. A standing robot drops unless it hangs on a gantry.",
  );
  expect(await modeNow()).toBe("stand");
  await page.screenshot({ path: "test-results/humanoid-confirm-damp.png" });
  // Enter answers the button in focus, which is Cancel.
  await page.keyboard.press("Enter");
  await expect(confirmation(page)).toBeHidden();
  expect(await modeNow()).toBe("stand");

  await controls(page)
    .getByRole("button", { name: "Set", exact: true })
    .click();
  await confirmation(page).getByRole("button", { name: "Set anyway" }).click();
  await expect(confirmation(page)).toBeHidden();
  await expect.poll(modeNow).toBe("damp");

  // Standing is safe, and needs no confirming.
  await position.fill("3");
  await controls(page)
    .getByRole("button", { name: "Set", exact: true })
    .click();
  await expect.poll(modeNow).toBe("stand");
  await expect(confirmation(page)).toBeHidden();
});

test("a DoCommand that damps the robot is sent only once confirmed", async ({
  page,
}) => {
  await control(page, "g1");
  await controls(page)
    .getByRole("textbox", { name: "DoCommand, as a JSON object" })
    .fill('{"command": "set_fsm_id", "id": 1}');
  await controls(page).getByRole("button", { name: "Send DoCommand" }).click();
  await expect(confirmation(page)).toContainText("mode 1 makes them go limp");
  const taken = async () =>
    (
      (await engine((link) => link.doCommand("g1", { taken: true })))
        .taken as unknown[]
    ).length;
  expect(await taken()).toBe(0);

  await confirmation(page).getByRole("button", { name: "Send anyway" }).click();
  await expect.poll(taken).toBe(1);
});

test("the Scene offers plans for the arms and none for the body", async ({
  page,
}) => {
  await page.goto(`${PAGE}#/scene`);
  await expect(page.getByTestId("scene")).toBeVisible({ timeout: 30_000 });
  await page.getByTestId("plan-a-move").click();
  const arms = page.getByRole("combobox", { name: "Arm" });
  await arms.click();
  await expect(page.getByRole("option")).toHaveText(["left-arm", "right-arm"]);
  await page.keyboard.press("Escape");
  await page.screenshot({ path: "test-results/humanoid-scene.png" });
});
