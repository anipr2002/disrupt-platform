import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { frameCount } from "./helpers";

/**
 * Tuning a motor's control loop on a machine the app runs: a fake board, an encoded
 * `gpio` motor on it, and Disrupt's simulated motor under it (`modules/robot`, built
 * here first, which needs Go). Through an engine these tests have to themselves.
 */

const ENGINE = { url: "ws://127.0.0.1:4785", token: "tuning" };
const PORT = 18088;
const ROOT = path.resolve(__dirname, "../../..");
const MODULE = path.join(ROOT, "target/robot-module/disrupt-robot");

test.describe.configure({ mode: "serial" });

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

/**
 * A machine whose motor has the gains `p`, `i` and `d`, in a fresh folder, with any
 * `more` components after it.
 */
function machineFile(
  p: number,
  i: number,
  d = 0,
  more: Record<string, unknown>[] = [],
): string {
  const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-tuning-"));
  const file = path.join(dir, "machine.json");
  const pins = { dir: "11", pwm: "13" };
  const config = {
    network: { bind_address: `localhost:${PORT}` },
    modules: [{ type: "local", name: "disrupt", executable_path: MODULE }],
    components: [
      { name: "board1", api: "rdk:component:board", model: "rdk:builtin:fake" },
      {
        name: "enc1",
        api: "rdk:component:encoder",
        model: "disrupt:sim:encoder",
        attributes: {
          board: "board1",
          pins,
          ticks_per_rotation: 1000,
          max_rpm: 120,
          time_constant_ms: 80,
          delay_ms: 5,
          deadband: 0.05,
        },
      },
      {
        name: "motor1",
        api: "rdk:component:motor",
        model: "rdk:builtin:gpio",
        attributes: {
          board: "board1",
          pins,
          encoder: "enc1",
          ticks_per_rotation: 1000,
          max_rpm: 120,
          control_parameters: { p, i, d },
        },
      },
      ...more,
    ],
  };
  writeFileSync(file, JSON.stringify(config, null, 2));
  return file;
}

test.beforeAll(() => {
  execFileSync("go", ["build", "-o", MODULE, "."], {
    cwd: path.join(ROOT, "modules/robot"),
    stdio: "inherit",
  });
});

test.beforeEach(async ({ page }) => {
  await engine((link) => link.disconnectMachine());
  await page.goto("/?port=4785&token=tuning&viam=1#/timeline");
  await page.evaluate(() => localStorage.clear());
  await page.reload();
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine());
});

const machineButton = (page: Page) => page.getByTestId("machine");
const tuning = (page: Page) => page.getByTestId("tuning");
const runs = (page: Page) => page.getByTestId("step-run");
const gain = (page: Page, term: string) =>
  tuning(page).getByRole("textbox", { name: `${term} gain` });

/** The sidebar's link to the machine's Tuning page. */
const tuningPage = (page: Page) =>
  page
    .getByRole("navigation", { name: "Places" })
    .getByRole("link", { name: "Tuning", exact: true });

/** Runs the machine in `file` and opens Tuning, at its motor. */
async function tuneMotorOf(page: Page, file: string) {
  await machineButton(page).click();
  await page.getByLabel("Machine address").fill(file);
  await page.getByRole("button", { name: "Run", exact: true }).click();
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected", {
    timeout: 30_000,
  });
  // viam-server answers before its module has built the motor, and Tuning is offered
  // once there is a motor.
  await expect(tuningPage(page)).toBeVisible({ timeout: 30_000 });
  await page.keyboard.press("Escape");
  await tuningPage(page).click();
  await expect(tuning(page)).toBeVisible();
}

test("shows the motor's gains from its configuration", async ({ page }) => {
  await tuneMotorOf(page, machineFile(0.09, 0.6));

  await expect(gain(page, "P")).toHaveValue("0.09");
  await expect(gain(page, "I")).toHaveValue("0.6");
  await expect(gain(page, "D")).toHaveValue("0");
});

test("measures a step and draws it", async ({ page }) => {
  await tuneMotorOf(page, machineFile(0.09, 0.6));

  await tuning(page).getByRole("button", { name: "Step", exact: true }).click();

  await expect(runs(page)).toHaveCount(1, { timeout: 15_000 });
  // A rise in whole milliseconds, under its heading.
  await expect(runs(page).first().getByRole("cell").first()).toHaveText(
    /^\d+$/,
  );
  await expect(page.getByTestId("step-chart").locator("path")).toHaveCount(1);
});

test("applies new gains, then steps with them, and keeps both runs to compare", async ({
  page,
}) => {
  const file = machineFile(0.09, 0.6);
  await tuneMotorOf(page, file);
  await tuning(page).getByRole("button", { name: "Step", exact: true }).click();
  await expect(runs(page)).toHaveCount(1, { timeout: 15_000 });

  await gain(page, "P").fill("0.3");
  await tuning(page).getByRole("button", { name: "Apply and step" }).click();

  await expect(runs(page)).toHaveCount(2, { timeout: 20_000 });
  await expect(runs(page).first().getByRole("rowheader")).toHaveText("2");
  await expect(runs(page).first()).toContainText("P 0.3 · I 0.6 · D 0");
  await expect(page.getByTestId("step-chart").locator("path")).toHaveCount(2);
  const saved = JSON.parse(readFileSync(file, "utf8"));
  expect(saved.components[2].attributes.control_parameters.p).toBe(0.3);
  // The line that sets up a step fits the panel.
  const line = await tuning(page)
    .getByRole("textbox", { name: "Seconds to hold the step" })
    .boundingBox();
  const panel = await tuning(page).boundingBox();
  expect((line?.x ?? 0) + (line?.width ?? 0)).toBeLessThanOrEqual(
    (panel?.x ?? 0) + (panel?.width ?? 0),
  );
  await runs(page).last().scrollIntoViewIfNeeded();
  await page.screenshot({ path: "test-results/tuning-compare.png" });
});

test("ends a step at once when Stop is pressed", async ({ page }) => {
  await tuneMotorOf(page, machineFile(0.09, 0.6));
  await tuning(page)
    .getByRole("textbox", { name: "Seconds to hold the step" })
    .fill("20");
  await tuning(page).getByRole("button", { name: "Step", exact: true }).click();
  await expect(page.getByTestId("tuning-said")).toHaveText("Stepping…");

  // The one in the header, which stops everything; the motor has its own.
  await page.getByRole("button", { name: /^Stop (⌘|Ctrl)/ }).click();

  await expect(page.getByTestId("tuning-said")).toHaveText(
    "the step was stopped",
    { timeout: 5_000 },
  );
  await expect(runs(page)).toHaveCount(0);
});

test("says Stop cannot end a tune before it starts one", async ({ page }) => {
  await tuneMotorOf(page, machineFile(0.09, 0.6));

  await tuning(page).getByRole("button", { name: "Auto-tune" }).click();

  await expect(tuning(page)).toContainText(
    "Stop does not end a tune; shutting the machine down does.",
  );
});

test("auto-tune puts the gains viam-server found in the fields and the file", async ({
  page,
}) => {
  test.setTimeout(120_000);
  const file = machineFile(0.001, 0.001);
  await tuneMotorOf(page, file);

  await tuning(page).getByRole("button", { name: "Auto-tune" }).click();
  await tuning(page).getByRole("button", { name: "Tune now" }).click();

  await expect(gain(page, "P")).not.toHaveValue("0.001", { timeout: 60_000 });
  const saved = JSON.parse(readFileSync(file, "utf8"));
  const p = saved.components[2].attributes.control_parameters.p;
  expect(p).toBeGreaterThan(0.001);
  await expect(gain(page, "P")).toHaveValue(String(Number(p.toPrecision(6))));
});

test("offers each motor, and says which has no loop to tune", async ({
  page,
}) => {
  const file = machineFile(0.09, 0.6, 0, [
    { name: "motor2", api: "rdk:component:motor", model: "rdk:builtin:fake" },
  ]);
  await machineButton(page).click();
  await page.getByLabel("Machine address").fill(file);
  await page.getByRole("button", { name: "Run", exact: true }).click();
  await page.keyboard.press("Escape");
  await tuningPage(page).click({ timeout: 30_000 });
  const motors = page.getByRole("list", { name: "Motors" });
  // The simulated motor comes once the module has built it.
  await expect(motors.getByRole("button", { name: "motor1" })).toBeVisible({
    timeout: 30_000,
  });
  await expect(motors.getByRole("button")).toHaveCount(2);

  await motors.getByRole("button", { name: "motor2" }).click();

  await expect(page.getByTestId("tuning-none")).toContainText(
    "motor2 has no control loop",
  );
  await motors.getByRole("button", { name: "motor1" }).click();
  await expect(tuning(page)).toBeVisible();
});

/** Changes the configuration in `file` before the machine is run. */
function rewrite(
  file: string,
  change: (config: Record<string, unknown>) => void,
) {
  const config = JSON.parse(readFileSync(file, "utf8"));
  change(config);
  writeFileSync(file, JSON.stringify(config, null, 2));
  return file;
}

const reading = (page: Page) => page.getByTestId("tuning-reading");
const SAMPLED = "Sampled on the machine 1,000 times a second, and timed there.";

test("samples the motor on the machine, and says so, from one press", async ({
  page,
}) => {
  test.setTimeout(90_000);
  const file = machineFile(0.09, 0.6);
  await tuneMotorOf(page, file);
  await expect(reading(page)).toHaveText(/^Read by this app 50 times a second/);

  await tuning(page)
    .getByRole("button", { name: "Sample on the machine" })
    .click();

  await expect(reading(page)).toHaveText(SAMPLED, { timeout: 30_000 });
  await expect(
    tuning(page).getByRole("button", { name: "Sample on the machine" }),
  ).toHaveCount(0);
  const saved = JSON.parse(readFileSync(file, "utf8"));
  expect(saved.services).toEqual([
    {
      name: "sampler",
      api: "rdk:service:generic",
      model: "disrupt:robot:sampler",
      attributes: { components: ["motor1", "enc1"], rate_hz: 1000 },
    },
  ]);
  // A step now measures readings timed on the machine, and its run says so.
  await tuning(page).getByRole("button", { name: "Step", exact: true }).click();
  await expect(runs(page)).toHaveCount(1, { timeout: 15_000 });
  await expect(page.getByTestId("step-run-gains")).toContainText("· sampled");
  await page.screenshot({ path: "test-results/tuning-sampled.png" });
});

test("adds the motor to a sampler already on the machine", async ({ page }) => {
  test.setTimeout(90_000);
  const file = rewrite(machineFile(0.09, 0.6), (config) => {
    config.components = [
      ...(config.components as unknown[]),
      {
        name: "sensor1",
        api: "rdk:component:sensor",
        model: "rdk:builtin:fake",
      },
    ];
    config.services = [
      {
        name: "fast",
        api: "rdk:service:generic",
        model: "disrupt:robot:sampler",
        attributes: { components: ["sensor1"], rate_hz: 1000 },
      },
    ];
  });
  await tuneMotorOf(page, file);
  await expect(reading(page)).toHaveText(/^Read by this app/);

  await tuning(page)
    .getByRole("button", { name: "Sample on the machine" })
    .click();

  await expect(reading(page)).toHaveText(SAMPLED, { timeout: 30_000 });
  const saved = JSON.parse(readFileSync(file, "utf8"));
  expect(saved.services).toHaveLength(1);
  expect(saved.services[0].attributes.components).toEqual([
    "sensor1",
    "motor1",
    "enc1",
  ]);
});

test("asks where Disrupt's module is on a machine that does not load it", async ({
  page,
}) => {
  test.setTimeout(90_000);
  // viam-server's own fake encoder: a loop to tune, though it never turns.
  const file = rewrite(machineFile(0.09, 0.6), (config) => {
    delete config.modules;
    const components = config.components as {
      name: string;
      model: string;
      attributes?: unknown;
    }[];
    components[1] = {
      name: "enc1",
      model: "rdk:builtin:fake",
      api: "rdk:component:encoder",
    } as never;
  });
  await tuneMotorOf(page, file);

  await tuning(page)
    .getByRole("button", { name: "Sample on the machine" })
    .click();
  await expect(tuning(page)).toContainText(
    "This machine does not load Disrupt's module.",
  );
  await tuning(page)
    .getByLabel(/Where is disrupt-robot on it/)
    .fill(MODULE);
  await tuning(page)
    .getByRole("button", { name: "Add the module and sample" })
    .click();

  await expect(reading(page)).toHaveText(SAMPLED, { timeout: 30_000 });
  const saved = JSON.parse(readFileSync(file, "utf8"));
  expect(saved.modules).toEqual([
    { type: "local", name: "disrupt", executable_path: MODULE },
  ]);
});
