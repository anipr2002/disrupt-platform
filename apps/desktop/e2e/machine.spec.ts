import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { createConnection, createServer } from "node:net";
import { tmpdir, userInfo } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import {
  CONNECTING,
  chooseIn,
  frameCount,
  plotSignals,
  signalOption,
} from "./helpers";
import { gofmtProblems, runGo, runPython } from "./sdk";

/**
 * Connecting to a real viam-server with fake components (`e2e/fixtures/`), through an
 * engine these tests have to themselves. The connection belongs to the engine, so the
 * tests take turns and each starts disconnected.
 */

const MACHINE = "localhost:18080";
/** A machine that wants the API key `e2e-key-id` / `e2e-secret`. */
const LOCKED = "localhost:18081";
const ENGINE = { url: "ws://127.0.0.1:4782", token: "machine" };

test.describe.configure({ mode: "serial" });

/** Asks the engine directly, the way the app does. */
async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

test.beforeEach(async ({ page }) => {
  await engine((link) => link.disconnectMachine());
  await page.goto("/?port=4782&token=machine&viam=1#/timeline");
  // Each test starts from the demo, with no arrangement of plots saved.
  await page.evaluate(() => localStorage.clear());
  await page.reload();
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine());
});

const machineButton = (page: Page) => page.getByTestId("machine");
/** The home screen's list of machines, the demo last. */
const machineList = (page: Page) =>
  page.getByRole("list", { name: "Machines" });
/** A link in the sidebar, by the name of the place. */
const place = (page: Page, name: string) =>
  page
    .getByRole("navigation", { name: "Places" })
    .getByRole("link", { name, exact: true });
const atHome = (page: Page) =>
  expect(
    page.getByRole("heading", { name: "Machines", level: 1 }),
  ).toBeVisible();

/** Opens the machine popover, unless it is already open. */
async function openMenu(page: Page) {
  // Asked of the button: a popover fading out still counts as visible.
  if ((await machineButton(page).getAttribute("data-popup-open")) === null) {
    await machineButton(page).click();
  }
  await expect(machineButton(page)).toHaveAttribute("data-popup-open");
}

async function connect(page: Page, address: string) {
  await openMenu(page);
  await page.getByLabel("Machine address").fill(address);
  await page.getByRole("button", { name: "Connect", exact: true }).click();
}

/** Connects to `address` from the popover while another machine is connected. */
async function switchTo(page: Page, address: string) {
  await openMenu(page);
  await page.getByRole("button", { name: "Switch machine" }).click();
  await page.getByLabel("Machine address").fill(address);
  await page.getByRole("button", { name: "Connect", exact: true }).click();
}

test("connects to the machine at the address typed", async ({ page }) => {
  await connect(page, MACHINE);

  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
  await expect(machineButton(page)).toHaveText(MACHINE);
});

test("lists what is on the machine, cameras included", async ({ page }) => {
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );

  const components = page.getByRole("list", {
    name: "Components",
    exact: true,
  });

  await expect(components.getByRole("listitem")).toHaveText([
    /arm1\s*arm/,
    /base1\s*base/,
    /board1\s*board/,
    /button1\s*button/,
    /cam1\s*camera/,
    /encoder1\s*encoder/,
    /gantry1\s*gantry/,
    /generic1\s*generic/,
    /gripper1\s*gripper/,
    /pad1\s*input controller/,
    /motor1\s*motor/,
    /imu1\s*movement sensor/,
    /sensor1\s*sensor/,
    /servo1\s*servo/,
    /switch1\s*switch/,
  ]);
});

test("shows only the machine's signals once connected", async ({ page }) => {
  await connect(page, MACHINE);
  await page.keyboard.press("Escape");
  // The list draws only the rows in view, and which component answers first varies,
  // so look for each by name.
  const search = page.getByRole("searchbox", { name: "Search signals" });

  await search.fill("sensor1/a");
  await expect(signalOption(page, "sensor1/a")).toBeVisible();
  await search.fill("synthetic/0");
  await expect(signalOption(page, "synthetic/0")).toHaveCount(0);
});

test("plots the machine's numbers as they arrive", async ({ page }) => {
  await connect(page, MACHINE);
  await page.keyboard.press("Escape");

  // With nothing saved, the first signals found each get a plot, as for the demo.
  await expect.poll(() => plotSignals(page)).not.toEqual([]);
  const shown = (await plotSignals(page)).flat();
  expect(
    shown.every((name) =>
      /^(arm1|encoder1|gantry1|imu1|motor1|pad1|sensor1|servo1|switch1)\//.test(
        name,
      ),
    ),
  ).toBe(true);
  await expect(page.getByTestId("plot-readout").first()).not.toHaveText("");
});

test("connects from the machines, and opens the machine once connected", async ({
  page,
}) => {
  await place(page, "Machines").click();
  // The home screen opens on a ROS bridge; these machines are viam-servers.
  await page.getByTestId("connect-viam").click();
  await page.getByLabel("Machine address").fill(MACHINE);

  await page.getByRole("button", { name: "Connect", exact: true }).click();

  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
  await expect(page).toHaveURL(/#\/timeline$/);
  await expect(page.getByTestId("sidebar-machine")).toHaveText(MACHINE);
});

test("lists the connected machine first, with where it stands", async ({
  page,
}) => {
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
  await page.keyboard.press("Escape");

  await place(page, "Machines").click();

  const first = machineList(page).getByRole("listitem").first();
  await expect(first).toContainText(MACHINE);
  await expect(first.getByTestId("machine-row-state")).toHaveText("Connected");
  await page.screenshot({ path: "test-results/home-connected.png" });
  // Pressing it goes back to its pages, still connected.
  await first.getByRole("button", { name: new RegExp(`^${MACHINE}`) }).click();
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
});

test("keeps Stop in the same corner on every page", async ({ page }) => {
  await connect(page, MACHINE);
  await page.keyboard.press("Escape");
  // The one that stops everything, not a component's own Stop on Control.
  const stop = page.locator("header").getByRole("button", { name: /^Stop/ });
  const corner = async () => {
    const box = await stop.boundingBox();
    return box && { x: Math.round(box.x), y: Math.round(box.y) };
  };
  await expect(stop).toBeVisible();
  const onTimeline = await corner();

  for (const name of ["Machines", "Agents", "Control"]) {
    await place(page, name).click();
    await expect(place(page, name)).toHaveAttribute("aria-current", "page");
    expect(await corner()).toEqual(onTimeline);
  }
});

test("says how to reach the machine, on Connect", async ({ page }) => {
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
  await page.keyboard.press("Escape");

  await place(page, "Connect").click();

  await expect(
    page.getByRole("heading", { name: "Connect", level: 1 }),
  ).toBeVisible();
  await expect(page.locator("code").first()).toHaveText(MACHINE);
  await expect(page.getByTestId("connect-no-key")).toHaveText(
    "It asks for no API key.",
  );
  await page.screenshot({ path: "test-results/connect-page.png" });
});

test("says which machines answer, on the machines", async ({ page }) => {
  await page.evaluate(
    ([up, down]) =>
      localStorage.setItem(
        "disrupt.machines.v1",
        JSON.stringify(
          [up, down].map((address) => ({
            address,
            keyId: null,
            components: [],
            seenAt: Date.now(),
            config: null,
          })),
        ),
      ),
    [MACHINE, "localhost:1"],
  );

  await page.goto("/?port=4782&token=machine&viam=1");

  const row = (address: string) =>
    machineList(page)
      .getByRole("listitem")
      .filter({ has: page.getByText(address, { exact: true }) });
  await expect(row(MACHINE).getByTestId("machine-row-up")).toHaveAttribute(
    "data-up",
    "true",
  );
  await expect(
    row("localhost:1").getByTestId("machine-row-up"),
  ).toHaveAttribute("data-up", "false");
  await expect(row("localhost:1")).toContainText("Not answering");
  await page.screenshot({ path: "test-results/home-answering.png" });
});

test("adds a port when none is typed", async ({ page }) => {
  await connect(page, "nothing-here.invalid");

  await expect(machineButton(page)).toContainText("nothing-here.invalid:8080");
});

test("says why a machine cannot be reached, and keeps trying", async ({
  page,
}) => {
  await connect(page, "localhost:1");

  await expect(machineButton(page)).toHaveAttribute("data-state", "connecting");
  await expect(page.getByText(/could not reach localhost:1/)).toBeVisible();
});

test("asks for an address before connecting", async ({ page }) => {
  await connect(page, "   ");

  await expect(page.getByRole("alert").filter({ hasText: /./ })).toHaveText(
    "Type the machine's address, like 192.168.1.42:8080",
  );
});

test("shows Stop only while connected to something that can move", async ({
  page,
}) => {
  const stop = page.getByRole("button", { name: /^Stop/ });
  await expect(stop).toHaveCount(0);

  await connect(page, MACHINE);

  await expect(stop).toBeVisible();
});

test("stops the machine when Stop is pressed", async ({ page }) => {
  await connect(page, MACHINE);
  await page.keyboard.press("Escape");

  await page.getByRole("button", { name: /^Stop/ }).click();

  await expect(page.getByTestId("stop-said")).toHaveText("Stopped");
});

test("stops the machine from the keyboard, even while typing", async ({
  page,
}) => {
  await connect(page, MACHINE);
  await page.keyboard.press("Escape");
  // The shortcut works whenever Stop is showing, which is once connected.
  await expect(page.getByRole("button", { name: /^Stop/ })).toBeVisible();
  await page.getByRole("searchbox").focus();

  await page.keyboard.press("Meta+Period");

  await expect(page.getByTestId("stop-said")).toHaveText("Stopped");
});

test("goes back to the machines on disconnecting, and the demo is as it was", async ({
  page,
}) => {
  const demoPlots = await plotSignals(page);
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );

  await openMenu(page);
  await page.getByRole("button", { name: "Disconnect", exact: true }).click();

  await atHome(page);
  await machineList(page)
    .getByRole("button", { name: /^Demo signals/ })
    .click();
  await expect(machineButton(page)).toHaveText("Demo signals");
  await expect.poll(() => plotSignals(page)).toEqual(demoPlots);
});

test("keeps showing the machine after the page reloads", async ({ page }) => {
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );

  await page.reload();

  await expect(machineButton(page)).toHaveText(MACHINE);
  // The list draws only the rows in view, and signals arrive in no set order.
  await page
    .getByRole("searchbox", { name: "Search signals" })
    .fill("sensor1/a");
  await expect(signalOption(page, "sensor1/a")).toBeVisible();
});

/** Fills the key fields the popover offers when a machine asks for a key. */
async function giveKey(page: Page, key: string) {
  await page.getByLabel("API key ID").fill("e2e-key-id");
  await page.getByLabel("API key", { exact: true }).fill(key);
  await page.getByRole("button", { name: "Connect", exact: true }).click();
}

/** Pastes `text` into the field labelled `label`, the way a paste from the clipboard arrives. */
async function paste(page: Page, label: string, text: string) {
  await page.getByLabel(label, { exact: true }).evaluate((field, pasted) => {
    const data = new DataTransfer();
    data.setData("text/plain", pasted);
    field.dispatchEvent(
      new ClipboardEvent("paste", {
        clipboardData: data,
        bubbles: true,
        cancelable: true,
      }),
    );
  }, text);
}

// The engine keeps the last key given for each address while it runs, so these run in
// this order: no key, a wrong one, then the right one.
test("asks for an API key when the machine wants one", async ({ page }) => {
  await connect(page, LOCKED);

  await expect(page.getByTestId("key-problem")).toHaveText(
    "Needs an API key to connect.",
  );
  await expect(page.getByLabel("API key ID")).toBeFocused();
});

test("asks for an API key in the machine's row on the machines", async ({
  page,
}) => {
  await place(page, "Machines").click();
  await page.getByTestId("connect-viam").click();
  await page.getByLabel("Machine address").fill(LOCKED);

  await page.getByRole("button", { name: "Connect", exact: true }).click();

  const row = machineList(page).getByRole("listitem").first();
  await expect(row.getByTestId("key-problem")).toHaveText(
    "Needs an API key to connect.",
  );
  await expect(row.getByLabel("API key ID")).toBeFocused();
  // It waits here for the key rather than opening.
  await expect(page).not.toHaveURL(/#\/timeline$/);
  await page.screenshot({ path: "test-results/home-key.png" });
});

test("says when a machine refuses the API key, and asks again", async ({
  page,
}) => {
  await connect(page, LOCKED);

  await giveKey(page, "wrong");

  await expect(page.getByTestId("key-problem")).toContainText(
    "Refused that API key",
  );
  await expect(page.getByLabel("API key", { exact: true })).toHaveValue("");
  await expect(page.getByLabel("API key", { exact: true })).toBeFocused();
});

test("connects to a machine with its API key", async ({ page }) => {
  await engine((link) =>
    link.connectMachine(LOCKED, { id: "e2e-key-id", key: "wrong" }),
  );
  await page.reload();
  await openMenu(page);
  await expect(page.getByTestId("key-problem")).toContainText("Refused");

  await giveKey(page, "e2e-secret");

  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
  await expect(machineButton(page)).toHaveText(LOCKED);
  await expect(signalOption(page, "sensor1/a")).toBeVisible();
});

test("names the key's ID on Connect, never the key", async ({ page }) => {
  await engine((link) =>
    link.connectMachine(LOCKED, { id: "e2e-key-id", key: "e2e-secret" }),
  );
  await page.reload();
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );

  await place(page, "Connect").click();

  await expect(page.locator("code").nth(1)).toHaveText("e2e-key-id");
  await expect(page.getByText("e2e-secret")).toHaveCount(0);
});

test("offers the key id used last time when the machine asks again", async ({
  page,
}) => {
  await engine((link) =>
    link.connectMachine(LOCKED, { id: "e2e-key-id", key: "e2e-secret" }),
  );
  await page.reload();
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
  // As after the app restarts: the engine has forgotten the key, the list has not.
  await engine((link) =>
    link.connectMachine(LOCKED, { id: "e2e-key-id", key: "forgotten" }),
  );

  await openMenu(page);

  await expect(page.getByLabel("API key ID")).toHaveValue("e2e-key-id");
  await expect(page.getByLabel("API key", { exact: true })).toBeFocused();
});

test("asks for both parts of an API key", async ({ page }) => {
  await engine((link) => link.connectMachine(LOCKED, { id: "x", key: "y" }));
  await page.reload();
  await openMenu(page);
  await page.getByLabel("API key ID").fill("e2e-key-id");
  await page.getByLabel("API key", { exact: true }).fill("");

  await page.getByRole("button", { name: "Connect", exact: true }).click();

  await expect(page.getByRole("alert").filter({ hasText: /./ })).toHaveText(
    "An API key needs both its ID and the key",
  );
});

test("goes back to the machines when asking for a key is cancelled", async ({
  page,
}) => {
  await engine((link) => link.connectMachine(LOCKED, { id: "x", key: "y" }));
  await page.reload();
  await openMenu(page);

  await page.getByRole("button", { name: "Cancel" }).click();

  await atHome(page);
  await expect(machineList(page).getByTestId("machine-row-state")).toHaveCount(
    0,
  );
});

test("connects with the address and key in code pasted from the Viam app", async ({
  page,
}) => {
  await openMenu(page);

  await paste(
    page,
    "Machine address",
    `opts = RobotClient.Options.with_api_key(
    api_key='e2e-secret',
    api_key_id='e2e-key-id'
)
return await RobotClient.at_address('${LOCKED}', opts)`,
  );
  await expect(page.getByLabel("Machine address")).toHaveValue(LOCKED);
  await expect(page.getByText("With API key e2e-key-id")).toBeVisible();
  await page.getByRole("button", { name: "Connect", exact: true }).click();

  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
  await expect(machineButton(page)).toHaveText(LOCKED);
});

test("fills both key fields from a pasted key", async ({ page }) => {
  await engine((link) => link.connectMachine(LOCKED, { id: "x", key: "y" }));
  await page.reload();
  await openMenu(page);

  await paste(
    page,
    "API key ID",
    "viam login api-key --key-id e2e-key-id --key e2e-secret",
  );

  await expect(page.getByLabel("API key ID")).toHaveValue("e2e-key-id");
  await expect(page.getByLabel("API key", { exact: true })).toHaveValue(
    "e2e-secret",
  );
});

test("reconnects to a recent machine with one click, key and all", async ({
  page,
}) => {
  await engine((link) =>
    link.connectMachine(LOCKED, { id: "e2e-key-id", key: "e2e-secret" }),
  );
  await page.reload();
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
  await switchTo(page, MACHINE);
  await expect(machineButton(page)).toHaveText(MACHINE);

  await openMenu(page);
  await page.getByRole("button", { name: "Switch machine" }).click();
  const recent = page.getByRole("list", { name: "Recent machines" });
  await expect(recent).toContainText("with an API key");
  await recent.getByRole("button", { name: new RegExp(`^${LOCKED}`) }).click();

  await expect(machineButton(page)).toHaveText(LOCKED);
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
});

test("shows what was on a recent machine and when it was used", async ({
  page,
}) => {
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
  await page.getByRole("button", { name: "Disconnect", exact: true }).click();

  const row = machineList(page)
    .getByRole("listitem")
    .filter({ hasText: MACHINE });
  await expect(row).toContainText(
    "arm1, base1, board1, button1, cam1, encoder1, gantry1, generic1, gripper1, pad1, motor1, imu1, sensor1, servo1, switch1",
  );
  await expect(row).toContainText("just now");
});

test("narrows the recent machines to what is typed", async ({ page }) => {
  await engine((link) =>
    link.connectMachine(LOCKED, { id: "e2e-key-id", key: "e2e-secret" }),
  );
  await page.reload();
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
  await switchTo(page, MACHINE);
  await expect(machineButton(page)).toHaveText(MACHINE);
  await page.getByRole("button", { name: "Disconnect", exact: true }).click();
  const rows = machineList(page).getByRole("listitem");
  // The two machines, then the demo.
  await expect(rows).toHaveCount(3);

  await page.getByLabel("Machine address").fill("motor");

  await expect(rows).toHaveText([new RegExp(MACHINE)]);
});

test("goes back to the machine from switching", async ({ page }) => {
  await connect(page, MACHINE);
  await page.getByRole("button", { name: "Switch machine" }).click();

  await page.getByRole("button", { name: "Back" }).click();

  await expect(
    page.getByRole("list", { name: "Components", exact: true }),
  ).toBeVisible();
});

test("moves from the address field into the recent machines with the arrow keys", async ({
  page,
}) => {
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
  await page.getByRole("button", { name: "Disconnect", exact: true }).click();
  await atHome(page);
  await expect(page.getByLabel("Machine address")).toBeFocused();

  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");

  // Its pages open once it is connected.
  await expect(machineButton(page)).toHaveText(MACHINE);
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
});

test("never keeps an API key in the page's storage", async ({ page }) => {
  await engine((link) =>
    link.connectMachine(LOCKED, { id: "e2e-key-id", key: "e2e-secret" }),
  );
  await page.reload();
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );

  const stored = await page.evaluate(() => JSON.stringify(localStorage));

  expect(stored).toContain(LOCKED);
  expect(stored).not.toContain("e2e-secret");
});

test("forgets a recent machine when asked", async ({ page }) => {
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
  await page.getByRole("button", { name: "Disconnect", exact: true }).click();
  const row = machineList(page)
    .getByRole("listitem")
    .filter({ hasText: MACHINE });
  await row.hover();

  await row.getByRole("button", { name: `Forget ${MACHINE}` }).click();

  await expect(row).toHaveCount(0);
  await expect(machineList(page).getByRole("listitem")).toHaveText([
    /^Demo signals/,
  ]);
});

test("pulses the popover's edge only while connected", async ({ page }) => {
  await openMenu(page);
  const beam = page.getByTestId("machine-beam");
  await expect(beam).toHaveAttribute("data-live", "false");

  await connect(page, MACHINE);

  await expect(beam).toHaveAttribute("data-live", "true");
  await expect(beam.locator("[data-beam-bloom]")).toHaveCount(1);
  await page.screenshot({ path: "test-results/machine-connected.png" });
});

test("draws a gap where the machine was disconnected", async () => {
  // Checked on the engine: the plot draws whatever the engine says is a gap.
  await engine(async (link) => {
    await link.connectMachine(MACHINE);
    await expect
      .poll(async () => (await link.machine()).state)
      .toBe("connected");
    await expect
      .poll(async () =>
        (await link.catalog()).signals.some(
          (s) => s.source === MACHINE && s.name === "sensor1/a",
        ),
      )
      .toBe(true);
    await link.disconnectMachine();

    const { signals, latestNs } = await link.catalog();
    const signal = signals.find(
      (s) => s.source === MACHINE && s.name === "sensor1/a",
    );
    const [reading] = await link.read({
      signals: [signal?.id ?? -1],
      t0Ns: 0n,
      t1Ns: latestNs ?? 0n,
    });
    expect(reading.atEnd?.value).toBeNaN();
  });
});

/** The newest value the engine holds for the machine's signal `name`. */
async function newest(name: string): Promise<number | null> {
  return engine(async (link) => {
    const { signals } = await link.catalog();
    const signal = signals.find((s) => s.source === MACHINE && s.name === name);
    if (!signal) return null;
    const now = BigInt(Date.now()) * 1_000_000n;
    const [reading] = await link.read({
      signals: [signal.id],
      t0Ns: now,
      t1Ns: now,
    });
    return reading.atEnd?.value ?? null;
  });
}

const controls = (page: Page) => page.getByTestId("controls");
const said = (page: Page) => page.getByTestId("control-said");
/** Picks what to ask of the component, as a person does: by pressing its name. */
async function mode(page: Page, name: string) {
  await controls(page)
    .getByRole("group", { name: "What to do" })
    .getByText(name, { exact: true })
    .click();
  await expect(page.getByRole("radio", { name })).toBeChecked();
}
/** A number field in the controls, by its label. */
const field = (page: Page, name: string) =>
  controls(page).getByRole("textbox", { name, exact: true });

/** Connects to the fake machine and opens the controls for `component`. */
async function control(page: Page, component: string) {
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
  await page.getByRole("button", { name: `Control ${component}` }).click();
  await expect(controls(page)).toHaveAttribute("data-component", component);
}

/** Waits for the control panel to finish sliding open, for a screenshot. */
async function settled(page: Page) {
  const panel = page.locator('[data-panel="control"]');
  await expect.poll(async () => (await panel.boundingBox())?.width).toBe(320);
  await expect(page.locator("[data-view]")).toHaveCount(0);
}

test.describe("controls", () => {
  test.afterEach(async () => {
    // Nothing a test started may still be moving when the next one begins.
    await engine(async (link) => {
      if ((await link.machine()).state === "connected") await link.stop();
    });
  });

  test("are offered once a machine is connected, even one with only a sensor", async ({
    page,
  }) => {
    const toggle = place(page, "Control");
    await expect(toggle).toHaveCount(0);

    await connect(page, MACHINE);
    await expect(toggle).toBeVisible();

    // A machine with only a sensor on it: the sensor still takes a DoCommand.
    await engine((link) =>
      link.connectMachine(LOCKED, { id: "e2e-key-id", key: "e2e-secret" }),
    );
    await page.reload();
    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
    );
    await toggle.click();
    await expect(controls(page)).toHaveAttribute("data-component", "sensor1");
    await expect(
      controls(page).getByRole("textbox", {
        name: "DoCommand, as a JSON object",
      }),
    ).toBeVisible();
  });

  test("open from a component in the machine popover", async ({ page }) => {
    await control(page, "motor1");

    await expect(controls(page).getByRole("heading")).toHaveText("motor1");
    await expect(page.locator("[data-view]")).toHaveCount(0);
    await expect(
      page.getByRole("button", { name: "motor1 motor", pressed: true }),
    ).toBeVisible();
  });

  test("open on their page in the sidebar, beside the same plots", async ({
    page,
  }) => {
    await connect(page, MACHINE);
    await page.keyboard.press("Escape");
    await expect.poll(() => plotSignals(page)).not.toEqual([]);
    const plotted = await plotSignals(page);

    await place(page, "Control").click();
    await expect(controls(page)).toBeVisible();
    await expect(place(page, "Control")).toHaveAttribute(
      "aria-current",
      "page",
    );
    expect(await plotSignals(page)).toEqual(plotted);
    await page.screenshot({ path: "test-results/machine-control-page.png" });
    await place(page, "Timeline").click();

    await expect(controls(page)).toBeHidden();
    await expect(page.getByRole("listbox", { name: "Signals" })).toBeVisible();
  });

  test("run a motor at the power typed, from the keyboard", async ({
    page,
  }) => {
    await control(page, "motor1");

    await field(page, "Power").fill("35");
    await field(page, "Power").press("Enter");

    await expect(said(page)).toContainText("SetPower finished after");
    await expect.poll(() => newest("motor1/power")).toBe(0.35);
  });

  test("turn a motor and say when it is done", async ({ page }) => {
    await control(page, "motor1");
    await mode(page, "Turn");

    await field(page, "Turns").fill("2");
    await field(page, "Speed").fill("600");
    await page.getByRole("button", { name: "Turn", exact: true }).click();

    await expect(said(page)).toContainText("GoFor finished after");
  });

  test("say a long move is running until the component's own Stop", async ({
    page,
  }) => {
    await control(page, "motor1");
    await mode(page, "Turn");
    await field(page, "Turns").fill("100");
    await field(page, "Speed").fill("1");

    await page.getByRole("button", { name: "Turn", exact: true }).click();
    await expect(said(page)).toHaveText("Running GoFor…");
    await expect(said(page)).toHaveAttribute("data-tone", "live");
    await page.getByRole("button", { name: "Stop motor" }).click();

    await expect(said(page)).toHaveText("Stopped");
    await expect.poll(() => newest("motor1/power")).toBe(0);
  });

  test("say a long move ended when everything is stopped", async ({ page }) => {
    await control(page, "motor1");
    await mode(page, "Turn");
    await field(page, "Turns").fill("100");
    await field(page, "Speed").fill("1");
    await page.getByRole("button", { name: "Turn", exact: true }).click();
    await expect(said(page)).toHaveText("Running GoFor…");

    await page.keyboard.press("Meta+Period");

    await expect(said(page)).toHaveText("Stopped");
  });

  test("keep what was typed for each component", async ({ page }) => {
    await control(page, "motor1");
    await field(page, "Power").fill("12");

    await page.getByRole("button", { name: "servo1 servo" }).click();
    await page.getByRole("button", { name: "motor1 motor" }).click();

    await expect(field(page, "Power")).toHaveValue("12");
  });

  test("explain a number they cannot send, and send nothing", async ({
    page,
  }) => {
    await control(page, "servo1");
    const before = await newest("servo1/position");

    await field(page, "Angle").fill("45.5");
    await page.getByRole("button", { name: "Move", exact: true }).click();

    await expect(said(page)).toHaveText(
      "Angle must be whole degrees, 0 or more",
    );
    await expect(said(page)).toHaveAttribute("data-tone", "trouble");
    expect(await newest("servo1/position")).toBe(before);
  });

  test("move a servo", async ({ page }) => {
    await control(page, "servo1");

    await field(page, "Angle").fill("42");
    await page.getByRole("button", { name: "Move", exact: true }).click();

    await expect(said(page)).toContainText("Move finished after");
    await expect.poll(() => newest("servo1/position")).toBe(42);
  });

  test("say whether a gripper closed on something", async ({ page }) => {
    await control(page, "gripper1");

    await page.getByRole("button", { name: "Grab", exact: true }).click();

    await expect(said(page)).toHaveText(
      /^Grab finished after [\d.]+ s, holding (something|nothing)$/,
    );
  });

  test("spin a base", async ({ page }) => {
    await control(page, "base1");
    await mode(page, "Spin");

    await page.getByRole("button", { name: "Spin", exact: true }).click();

    await expect(said(page)).toContainText("Spin finished after");
  });

  test("start an arm where it is, and move its joints", async ({ page }) => {
    await control(page, "arm1");
    const joint0 = field(page, "Joint 0");
    await expect(joint0).not.toHaveValue("");
    await expect(controls(page)).toContainText(
      "Degrees for a joint that turns, millimetres for one that slides.",
    );
    const here = Number(await joint0.inputValue());
    expect(here).toBeCloseTo((await newest("arm1/joint0")) ?? Number.NaN, 2);

    await joint0.fill(String(here + 5));
    await page.getByRole("button", { name: "Move joints" }).click();

    await expect(said(page)).toContainText(
      "MoveToJointPositions finished after",
    );
    await expect
      .poll(async () => (await newest("arm1/joint0")) ?? Number.NaN)
      .toBeCloseTo(here + 5, 2);
    await settled(page);
    await page.screenshot({ path: "test-results/control-arm.png" });
  });

  test("move the end of an arm to the pose it is at", async ({ page }) => {
    await control(page, "arm1");
    await mode(page, "Pose");
    await expect(field(page, "X")).not.toHaveValue("");
    const x = Number(await field(page, "X").inputValue());
    expect(x).toBeCloseTo((await newest("arm1/end/x")) ?? Number.NaN, 2);

    await page.getByRole("button", { name: "Move to pose" }).click();

    await expect(said(page)).toContainText("MoveToPosition finished after");
  });

  test("start a gantry where it is, and move an axis", async ({ page }) => {
    await control(page, "gantry1");
    const axis0 = field(page, "Axis 0");
    await expect(axis0).not.toHaveValue("");
    const here = Number(await axis0.inputValue());

    await axis0.fill(String(here + 1));
    await page.getByRole("button", { name: "Move", exact: true }).click();

    await expect(said(page)).toContainText("MoveToPosition finished after");
    await expect
      .poll(async () => (await newest("gantry1/axis0")) ?? Number.NaN)
      .toBeCloseTo(here + 1, 2);
    await expect(
      page.getByRole("button", { name: "Stop gantry" }),
    ).toBeVisible();
  });

  test("set a switch, which has no Stop of its own", async ({ page }) => {
    await control(page, "switch1");

    await field(page, "Position").fill("1");
    await page.getByRole("button", { name: "Set", exact: true }).click();

    await expect(said(page)).toContainText("SetPosition finished after");
    await expect.poll(() => newest("switch1/position")).toBe(1);
    await expect(page.getByRole("button", { name: "Stop switch" })).toHaveCount(
      0,
    );
  });

  test("push a button", async ({ page }) => {
    await control(page, "button1");

    await page.getByRole("button", { name: "Push", exact: true }).click();

    await expect(said(page)).toContainText("Push finished after");
  });

  test("set a board's pin high, and ask for a pin first", async ({ page }) => {
    await control(page, "board1");

    await page.getByRole("button", { name: "Set high" }).click();
    await expect(said(page)).toHaveText("Pin is needed");

    await field(page, "Pin").fill("11");
    await page.getByRole("button", { name: "Set high" }).click();

    await expect(said(page)).toContainText("SetGPIO finished after");
  });

  test("write to a board's analog output", async ({ page }) => {
    await control(page, "board1");
    await mode(page, "Analog");

    await field(page, "Pin").fill("out1");
    await field(page, "Value").fill("512");
    await page.getByRole("button", { name: "Write", exact: true }).click();

    await expect(said(page)).toContainText("WriteAnalog finished after");
  });

  test("send a DoCommand to a component with no other controls, and show its answer", async ({
    page,
  }) => {
    await control(page, "generic1");
    const text = controls(page).getByRole("textbox", {
      name: "DoCommand, as a JSON object",
    });

    await text.fill("[1]");
    await page.getByRole("button", { name: "Send DoCommand" }).click();
    await expect(said(page)).toHaveText(
      "DoCommand takes a JSON object, in braces",
    );

    await text.fill('{"ping": 1}');
    await page.getByRole("button", { name: "Send DoCommand" }).click();

    await expect(said(page)).toContainText("DoCommand finished after");
    // On a machine with many components, the list scrolls and the answer stays on
    // screen.
    await expect(page.getByTestId("do-command-answer")).toBeInViewport();
    await expect(
      page.getByRole("button", { name: "generic1 generic", pressed: true }),
    ).toBeInViewport();
    await settled(page);
    await page.screenshot({ path: "test-results/control-do-command.png" });
  });

  test("show a camera live, with its size and how fast pictures come", async ({
    page,
  }) => {
    await control(page, "cam1");
    const picture = page.getByTestId("camera-picture");

    await expect(page.getByTestId("camera-line")).toHaveText(
      /^\d+ × \d+ px · [\u2007\d]\d fps$/,
    );
    // It keeps asking: more pictures arrive while the panel shows the camera.
    const drawn = Number(await picture.getAttribute("data-pictures"));
    await expect
      .poll(async () => Number(await picture.getAttribute("data-pictures")))
      .toBeGreaterThan(drawn + 3);
    await expect(picture).toBeInViewport();
    await expect(
      controls(page).getByRole("textbox", {
        name: "DoCommand, as a JSON object",
      }),
    ).toHaveCount(0);
    await settled(page);
    await page.screenshot({ path: "test-results/control-camera.png" });
  });

  test("stop asking a camera for pictures once another component is chosen", async ({
    page,
  }) => {
    // Counts the pictures the page asks the engine for. The page is already loaded,
    // so the socket it holds is patched through its prototype.
    await page.evaluate(() => {
      const send = WebSocket.prototype.send;
      const counted = window as unknown as { imagesAsked: number };
      counted.imagesAsked = 0;
      WebSocket.prototype.send = function (data) {
        if (typeof data === "string" && data.includes('"type":"image"')) {
          counted.imagesAsked += 1;
        }
        return send.call(this, data);
      };
    });
    const asked = () =>
      page.evaluate(
        () => (window as unknown as { imagesAsked: number }).imagesAsked,
      );
    await control(page, "cam1");
    await expect(page.getByTestId("camera-line")).toContainText("fps");
    await expect.poll(asked).toBeGreaterThan(3);

    await page.getByRole("button", { name: "motor1 motor" }).click();
    await expect(page.getByTestId("camera-picture")).toHaveCount(0);
    const then = await asked();
    await page.waitForTimeout(500);

    expect(await asked()).toBe(then);
  });

  test("press an input controller's button", async ({ page }) => {
    await control(page, "pad1");

    await page.getByRole("button", { name: "Press", exact: true }).click();

    await expect(said(page)).toContainText("TriggerEvent finished after");
  });

  test("move an input controller's axis, and refuse one beyond full", async ({
    page,
  }) => {
    await control(page, "pad1");
    await mode(page, "Axis");

    await field(page, "Value").fill("2");
    await page.getByRole("button", { name: "Move axis" }).click();
    await expect(said(page)).toHaveText("Value goes from −1 to 1");

    await field(page, "Value").fill("-0.5");
    await page.getByRole("button", { name: "Move axis" }).click();

    await expect(said(page)).toContainText("TriggerEvent finished after");
  });

  test("keep DoCommand out of the way for a component with controls", async ({
    page,
  }) => {
    await control(page, "motor1");
    const text = controls(page).getByRole("textbox", {
      name: "DoCommand, as a JSON object",
    });
    await expect(text).toHaveCount(0);

    await page.getByRole("button", { name: "DoCommand" }).click();

    await expect(text).toBeVisible();
  });

  test("say anything started stops if the app loses the machine", async ({
    page,
  }) => {
    await control(page, "motor1");

    await expect(page.locator("#control-panel")).toContainText(
      "Anything started here stops by itself if this app loses the machine.",
    );
    await settled(page);
    await page.screenshot({ path: "test-results/control-motor.png" });
  });
});

/** A configuration file in a folder of its own, for the engine to run. */
function machineFile(port: number, components = SENSOR_ONLY): string {
  const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-"));
  const file = path.join(dir, "machine.json");
  writeFileSync(file, configText(port, components));
  return file;
}

const SENSOR_ONLY = [
  { name: "sensor1", api: "rdk:component:sensor", model: "rdk:builtin:fake" },
];

const configText = (port: number, components: object[]) =>
  JSON.stringify(
    { network: { bind_address: `localhost:${port}` }, components },
    null,
    2,
  );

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

async function run(page: Page, file: string) {
  await openMenu(page);
  await page.getByLabel("Machine address").fill(file);
  await expect(
    page.getByRole("button", { name: "Run", exact: true }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Run", exact: true }).click();
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected", {
    timeout: 20_000,
  });
}

test.describe("machines Disrupt runs", () => {
  test("run from a config file typed where the address goes", async ({
    page,
  }) => {
    const file = machineFile(18085);

    await run(page, file);

    await expect(machineButton(page)).toHaveText("localhost:18085");
    await expect(page.getByTestId("machine-run")).toHaveText(
      `Run by Disrupt from ${file}`,
    );
    await expect(
      page
        .getByRole("list", { name: "Components", exact: true })
        .getByRole("listitem"),
    ).toHaveText([/sensor1\s*sensor/]);
  });

  test("show what the machine logged, under the plots", async ({ page }) => {
    await run(page, machineFile(18085));
    await page.keyboard.press("Escape");

    await page.getByRole("button", { name: "Log", exact: true }).click();

    const entries = page.getByRole("list", { name: "Log entries" });
    await expect(
      entries.getByText("viam-server", { exact: false }).first(),
    ).toBeVisible();
    await expect(page.getByTestId("log-count")).toHaveText(/^\d[\d,]* entr/);
    await expect(
      page.getByTestId("log-marks").locator("span").first(),
    ).toBeAttached();
    await page.screenshot({ path: "test-results/machine-log.png" });
  });

  test("show all of an entry when it is pressed", async ({ page }) => {
    await run(page, machineFile(18085));
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Log", exact: true }).click();

    const first = page
      .getByRole("list", { name: "Log entries" })
      .getByRole("button")
      .first();
    await first.click();

    await expect(first).toHaveAttribute("aria-expanded", "true");
    await expect(
      page.getByRole("list", { name: "Log entries" }).locator("pre").first(),
    ).toBeVisible();
  });

  test("list the whole log on its own page, narrowed by level and text", async ({
    page,
  }) => {
    await run(page, machineFile(18085));
    await page.keyboard.press("Escape");

    await place(page, "Logs").click();

    const entries = page.getByRole("list", { name: "Log entries" });
    const count = page.getByTestId("logs-count");
    await expect(
      entries.getByText("viam-server", { exact: false }).first(),
    ).toBeVisible();
    await expect(count).toHaveText(/^\d[\d,]* entr(y|ies)$/);
    // The plots give way to the log.
    await expect(page.getByTestId("trace-view")).toHaveCount(0);
    // Each entry says its level in a badge of its own.
    await expect(
      entries.locator('li[data-level="info"]').first().getByTestId("log-level"),
    ).toHaveText("Info");
    await page.screenshot({ path: "test-results/machine-logs-page.png" });

    await page.getByText("Warnings", { exact: true }).click();
    await expect(count).toHaveText(/match|Nothing matches/);
    await expect(
      entries.locator('li[data-level="info"], li[data-level="debug"]'),
    ).toHaveCount(0);
    await expect(
      entries.getByTestId("log-level").filter({ hasText: /^(Info|Debug)$/ }),
    ).toHaveCount(0);

    await page.getByText("All", { exact: true }).click();
    await page
      .getByRole("searchbox", { name: "Search the log" })
      .fill("nothing-says-this-zq");
    await expect(count).toHaveText("Nothing matches");
    await expect(entries.getByRole("listitem")).toHaveCount(0);
  });

  test("mark the log's errors in red, with the component they are about", async ({
    page,
  }) => {
    // A pose tracker has no fake, so viam-server cannot build it and says so.
    await run(
      page,
      machineFile(18085, [
        ...SENSOR_ONLY,
        {
          name: "tracker1",
          api: "rdk:component:pose_tracker",
          model: "rdk:builtin:fake",
        },
      ]),
    );
    await page.keyboard.press("Escape");

    await place(page, "Logs").click();

    const failed = page
      .getByRole("list", { name: "Log entries" })
      .locator('li[data-level="error"]')
      .filter({ hasText: "tracker1" })
      .first();
    await expect(failed.getByTestId("log-level")).toHaveText("Error");
    await expect(failed).toContainText("pose tracker");
    await page.screenshot({ path: "test-results/machine-logs-errors.png" });
  });

  test("turn viam-server's debug logging on and off from the log", async ({
    page,
  }) => {
    const file = machineFile(18085);
    await run(page, file);
    await page.keyboard.press("Escape");
    await place(page, "Logs").click();
    const debug = page.getByRole("button", { name: "Debug logging" });
    await expect(debug).toHaveAttribute("aria-pressed", "false");

    await debug.click();

    await expect(debug).toHaveAttribute("aria-pressed", "true");
    expect(JSON.parse(readFileSync(file, "utf8")).log).toContainEqual({
      pattern: "*",
      level: "debug",
    });
    // viam-server applies it without starting again, and says more.
    await expect(
      page
        .getByRole("list", { name: "Log entries" })
        .locator('li[data-level="debug"]')
        .first(),
    ).toBeVisible({ timeout: 20_000 });
    // Not every call this app makes to read the machine: those would bury the rest.
    await page.waitForTimeout(3_000);
    await expect(
      page
        .getByRole("list", { name: "Log entries" })
        .locator('li[data-level="debug"]')
        .filter({ hasText: "rdk.networking.grpc_requests" }),
    ).toHaveCount(0);
    await page.screenshot({ path: "test-results/machine-logs-debug.png" });

    await debug.click();

    await expect(debug).toHaveAttribute("aria-pressed", "false");
    expect(JSON.parse(readFileSync(file, "utf8"))).not.toHaveProperty("log");
  });

  test("narrow the log to one component by pressing its chip", async ({
    page,
  }) => {
    await run(page, machineFile(18085));
    await page.keyboard.press("Escape");
    await place(page, "Logs").click();
    const entries = page.getByRole("list", { name: "Log entries" });

    await entries
      .getByRole("button", { name: "Only sensor sensor1" })
      .first()
      .click();

    await expect(
      page.getByRole("searchbox", { name: "Search the log" }),
    ).toHaveValue("rdk:component:sensor/sensor1");
    await expect(entries.locator("li").first()).toBeVisible();
    await expect(
      entries.locator("li").filter({ hasNotText: "sensor1" }),
    ).toHaveCount(0);
  });

  test("offer no log for a machine Disrupt did not start", async ({ page }) => {
    await connect(page, MACHINE);
    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
    );

    await expect(
      page.getByRole("button", { name: "Log", exact: true }),
    ).toHaveCount(0);
    await expect(
      page.getByRole("button", { name: "Edit configuration" }),
    ).toHaveCount(0);
    await expect(place(page, "Configure")).toHaveCount(0);
    await expect(place(page, "Logs")).toHaveCount(0);
    await expect(place(page, "Tuning")).toHaveCount(0);
  });

  test("edit the configuration, and viam-server applies it", async ({
    page,
  }) => {
    const file = machineFile(18085);
    await run(page, file);
    await page.getByRole("button", { name: "Edit configuration" }).click();
    const editor = page.getByRole("textbox", { name: "Configuration file" });
    await expect(editor).toHaveValue(configText(18085, SENSOR_ONLY));
    await expect(page.getByTestId("config-path")).toHaveText(file);

    await editor.fill(
      configText(18085, [
        ...SENSOR_ONLY,
        {
          name: "sensor2",
          api: "rdk:component:sensor",
          model: "rdk:builtin:fake",
        },
      ]),
    );
    await editor.press("Meta+s");

    await expect(page.getByTestId("config-said")).toHaveText(
      "Saved. viam-server applies it by itself; each part says how it stands.",
    );
    expect(readFileSync(file, "utf8")).toContain("sensor2");
    await openMenu(page);
    await expect(
      page
        .getByRole("list", { name: "Components", exact: true })
        .getByRole("listitem"),
    ).toHaveText([/sensor1\s*sensor/, /sensor2\s*sensor/], { timeout: 15_000 });
  });

  test("refuse to save what is not JSON, and change nothing", async ({
    page,
  }) => {
    const file = machineFile(18085);
    await run(page, file);
    await page.getByRole("button", { name: "Edit configuration" }).click();
    const editor = page.getByRole("textbox", { name: "Configuration file" });
    await expect(editor).not.toHaveValue("");

    await editor.fill('{ "components": [ }');
    await page.getByRole("button", { name: "Save", exact: true }).click();

    await expect(page.getByTestId("config-said")).toHaveText(/^Not JSON: /);
    await expect(page.getByTestId("config-said")).not.toHaveText(
      /^Not JSON: JSON/,
    );
    await expect(page.getByTestId("config-said")).toHaveAttribute(
      "data-trouble",
      "true",
    );
    expect(readFileSync(file, "utf8")).toBe(configText(18085, SENSOR_ONLY));
    await page.screenshot({ path: "test-results/machine-config.png" });
  });

  test("shut the machine down when it is let go", async ({ page }) => {
    await run(page, machineFile(18085));
    expect(await listening(18085)).toBe(true);

    await page.getByRole("button", { name: "Shut down" }).click();

    await atHome(page);
    await expect.poll(() => listening(18085), { timeout: 15_000 }).toBe(false);
  });

  test("run a recent file again with one click", async ({ page }) => {
    const file = machineFile(18085);
    await run(page, file);
    await page.getByRole("button", { name: "Shut down" }).click();
    await atHome(page);

    await machineList(page)
      .getByRole("button", {
        name: new RegExp(`^${file.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}`),
      })
      .click();

    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
      {
        timeout: 20_000,
      },
    );
    await openMenu(page);
    await expect(page.getByTestId("machine-run")).toContainText(file);
  });

  test("say when viam-server stops by itself, and run it again", async ({
    page,
  }) => {
    // Components that are not a list, which viam-server cannot start with.
    const file = machineFile(18086);
    writeFileSync(
      file,
      JSON.stringify({
        network: { bind_address: "localhost:18086" },
        components: "not a list",
      }),
    );
    await openMenu(page);
    await page.getByLabel("Machine address").fill(file);
    await page.getByRole("button", { name: "Run", exact: true }).click();

    await expect(page.getByTestId("machine-run")).toHaveText(
      /^viam-server stopped \(exit status: \d+\)\. Its log says why\.$/,
      { timeout: 30_000 },
    );
    await expect(page.getByRole("button", { name: "Run again" })).toBeVisible();

    // Mended, it runs.
    writeFileSync(file, configText(18086, SENSOR_ONLY));
    await page.getByRole("button", { name: "Run again" }).click();

    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
      { timeout: 20_000 },
    );
  });

  test("refuse to run where something else answers already", async ({
    page,
  }) => {
    // Another program on the port, which is what would be reached instead.
    const taken = createServer().listen(18086, "127.0.0.1");
    try {
      await openMenu(page);
      await page.getByLabel("Machine address").fill(machineFile(18086));
      await page.getByRole("button", { name: "Run", exact: true }).click();

      await expect(
        page.getByText(
          "something else already answers at localhost:18086; give this machine another port in network.bind_address",
        ),
      ).toBeVisible();
      await expect(machineButton(page)).not.toHaveAttribute(
        "data-state",
        "connected",
      );
    } finally {
      taken.close();
    }
  });
});

test.describe("parts that fail", () => {
  /** A motor whose encoder is not in the configuration, beside a sensor that works. */
  const BROKEN = [
    ...SENSOR_ONLY,
    {
      name: "motor1",
      api: "rdk:component:motor",
      model: "rdk:builtin:fake",
      attributes: { encoder: "encoder1", ticks_per_rotation: 1 },
    },
  ];
  const ENCODER = {
    name: "encoder1",
    api: "rdk:component:encoder",
    model: "rdk:builtin:fake",
  };

  /** That machine, with a module whose program is not there. */
  function brokenFile(): string {
    const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-"));
    const file = path.join(dir, "machine.json");
    writeFileSync(
      file,
      JSON.stringify(
        {
          network: { bind_address: "localhost:18085" },
          modules: [
            {
              type: "local",
              name: "gone",
              executable_path: path.join(dir, "not-there"),
            },
          ],
          components: BROKEN,
        },
        null,
        2,
      ),
    );
    return file;
  }

  const failing = (page: Page) => page.getByRole("list", { name: "Failing" });

  test("say what failed and why, from every page", async ({ page }) => {
    await run(page, brokenFile());

    await expect(machineButton(page)).toContainText("2 failing", {
      timeout: 10_000,
    });
    const motor = failing(page).locator('li[data-failing="motor1"]');
    await expect(motor).toContainText("motor");
    await expect(motor).toContainText("encoder1");
    const module = failing(page).locator('li[data-failing="gone"]');
    await expect(module).toContainText("module");
    await expect(module).toContainText("not-there");
    // viam-server leaves a part it could not build off the machine's list.
    await expect(
      page.getByRole("list", { name: "Components", exact: true }),
    ).not.toContainText("motor1");
    await page.screenshot({ path: "test-results/failing-popover.png" });

    await page.keyboard.press("Escape");
    await place(page, "Agents").click();
    await expect(page.getByTestId("sidebar-failing")).toHaveText("2 failing", {
      useInnerText: true,
    });
  });

  test("mark where a part failed on the timeline, in red", async ({ page }) => {
    await run(page, brokenFile());
    await page.keyboard.press("Escape");

    const marks = page.getByTestId("health-marks");
    const motor = marks.locator('[data-failed="true"][title*="motor1 failed"]');
    await expect(motor).toBeVisible({ timeout: 10_000 });
    await expect(motor).toHaveAttribute("title", /encoder1/);
    await expect(
      marks.locator('[data-failed="true"][title*="Module gone failed"]'),
    ).toBeVisible();
  });

  test("list a component that failed to start on Control, with why", async ({
    page,
  }) => {
    await run(page, brokenFile());
    await page.keyboard.press("Escape");

    await place(page, "Control").click();

    const failed = page
      .getByRole("list", { name: "Failed to start" })
      .locator('li[data-failing="motor1"]');
    await expect(failed).toContainText("encoder1", { timeout: 10_000 });
    await expect(
      page.getByRole("list", { name: "Components to control" }),
    ).not.toContainText("motor1");
  });

  test("show a failed component on Configure, and its recovery once fixed", async ({
    page,
  }) => {
    const file = brokenFile();
    await run(page, file);
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog", { name: "Machine" })).toBeHidden();
    await place(page, "Configure").click();

    const motor = page.locator('li[data-part="motor1"]');
    await expect(motor).toHaveAttribute("data-state", "unhealthy", {
      timeout: 10_000,
    });
    await expect(motor).toContainText("encoder1");
    await expect(
      page
        .getByRole("list", { name: "Services and modules failing" })
        .locator('li[data-failing="gone"]'),
    ).toContainText("not-there");
    await page.screenshot({ path: "test-results/failing-configure.png" });

    const editor = page.getByRole("textbox", { name: "Configuration file" });
    const fixed = JSON.parse(readFileSync(file, "utf8"));
    fixed.components = [...BROKEN, ENCODER];
    await editor.fill(JSON.stringify(fixed, null, 2));
    await editor.press("Meta+s");

    await expect(motor).toHaveAttribute("data-state", "ready", {
      timeout: 15_000,
    });
    // Its reason goes with the failure.
    await expect(motor.locator("p")).toHaveCount(0);
    await expect(page.getByTestId("sidebar-failing")).toHaveText("1 failing", {
      useInnerText: true,
    });
    await place(page, "Timeline").click();
    await expect(
      page.getByTestId("health-marks").locator('[data-failed="false"]').first(),
    ).toHaveAttribute("title", /motor1 recovered/);
  });
});

test.describe("the command palette", () => {
  const palette = (page: Page) =>
    page.getByRole("dialog", { name: "Search or run" });

  /** Opens the palette with ⌘K and types `query`. */
  async function find(page: Page, query: string) {
    await page.keyboard.press("Meta+k");
    await expect(palette(page)).toBeVisible();
    await page.keyboard.type(query);
  }

  test.afterEach(async () => {
    await engine(async (link) => {
      if ((await link.machine()).state === "connected") await link.stop();
    });
  });

  test("opens the controls for a component typed", async ({ page }) => {
    await connect(page, MACHINE);
    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
    );
    await page.keyboard.press("Escape");

    await find(page, "motor1");
    await expect(
      palette(page).getByRole("option", { selected: true }),
    ).toHaveAccessibleName("Control motor1 motor");
    await page.keyboard.press("Enter");

    await expect(controls(page)).toHaveAttribute("data-component", "motor1");
    await expect(palette(page)).toBeHidden();
  });

  test("stops everything that can move, at once", async ({ page }) => {
    await connect(page, MACHINE);
    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
    );
    await page.keyboard.press("Escape");

    await find(page, "stop");
    await page.keyboard.press("Enter");

    await expect(page.getByTestId("stop-said")).toHaveText("Stopped");
  });
});

test.describe("the pages only a Viam machine has", () => {
  test.afterEach(async () => {
    await engine(async (link) => {
      if ((await link.machine()).state === "connected") await link.stop();
    });
  });

  test("should be hidden everywhere unless the address asks for them", async ({
    page,
  }) => {
    // The switch is off: no `viam=1` in the address.
    await page.goto("/?port=4782&token=machine#/timeline");
    await connect(page, MACHINE);
    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
      CONNECTING,
    );

    // The popover lists the components, but none opens a page of controls.
    await expect(
      page.getByRole("list", { name: "Components", exact: true }),
    ).toContainText("motor1");
    await expect(
      page.getByRole("button", { name: "Control motor1" }),
    ).toHaveCount(0);
    await page.keyboard.press("Escape");

    const places = page.getByRole("navigation", { name: "Places" });
    await expect(place(page, "Dashboards")).toBeVisible();
    for (const hidden of ["Control", "Scene", "Connect", "Logs", "Configure"])
      await expect(
        places.getByRole("link", { name: hidden, exact: true }),
      ).toHaveCount(0);
    // Stop is still one action away.
    await expect(page.getByRole("button", { name: /^Stop/ })).toBeVisible();
    await page.screenshot({ path: "test-results/viam-pages-hidden.png" });

    // A page asked for by its address falls back to the timeline.
    await page.goto("/?port=4782&token=machine#/control");
    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
      CONNECTING,
    );
    await expect(controls(page)).toHaveCount(0);
    await expect(page.getByTestId("trace-view")).toBeVisible();

    const palette = page.getByRole("dialog", { name: "Search or run" });
    await page.keyboard.press("Meta+k");
    await expect(palette).toBeVisible();
    await page.keyboard.type("motor1");
    await expect(palette.getByRole("option", { name: /^Control/ })).toHaveCount(
      0,
    );
    await page.keyboard.press("Meta+a");
    await page.keyboard.type("Go to");
    await expect(palette.getByRole("option").first()).toBeVisible();
    await expect(
      palette.getByRole("option", { name: /Control|Scene|Configure|Logs/ }),
    ).toHaveCount(0);
    await page.screenshot({
      path: "test-results/viam-pages-hidden-palette.png",
    });
    await page.keyboard.press("Escape");

    await page.keyboard.press("?");
    const sheet = page.getByTestId("shortcuts");
    await expect(
      sheet.getByRole("region", { name: "Dashboards" }),
    ).toBeVisible();
    await expect(sheet.getByRole("region", { name: "Machines" })).toHaveCount(
      0,
    );
    await page.screenshot({
      path: "test-results/viam-pages-hidden-shortcuts.png",
    });
  });

  test("should be listed when the address asks for them", async ({ page }) => {
    await connect(page, MACHINE);
    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
      CONNECTING,
    );
    await page.keyboard.press("Escape");

    await expect(place(page, "Control")).toBeVisible();
    await expect(place(page, "Connect")).toBeVisible();
  });
});

test.describe("machines Disrupt makes", () => {
  const newMachine = (page: Page) =>
    page.getByRole("form", { name: "New machine" });
  const row = (page: Page, name: string) =>
    machineList(page)
      .getByRole("listitem")
      .filter({
        has: page.getByRole("button", { name: new RegExp(`^${name}`) }),
      });
  /** A name no other test in this run has used. */
  const fresh = (base: string) => `${base}-${Date.now() % 1_000_000}`;

  test("makes a machine with simulated parts, and opens it", async ({
    page,
  }) => {
    const name = fresh("bench arm");
    await place(page, "Machines").click();

    await page.getByRole("button", { name: "New machine" }).click();

    const form = newMachine(page);
    // A name is offered, ready to be typed over.
    await expect(form.getByLabel("Name")).toBeFocused();
    await expect(form.getByLabel("Name")).toHaveValue(/^machine-\d+$/);
    await expect(form.getByLabel("Simulated parts")).toBeChecked();
    await page.keyboard.type(name);
    await page.screenshot({ path: "test-results/new-machine.png" });
    await form.getByRole("button", { name: "Create and open" }).click();

    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
      {
        timeout: 20_000,
      },
    );
    await expect(page).toHaveURL(/#\/timeline$/);
    await expect(page.getByTestId("sidebar-machine")).toHaveText(name);
    await expect(machineButton(page)).toHaveText(name);
    // Every kind of part is there to drive.
    await place(page, "Control").click();
    const parts = page.getByRole("list", { name: "Components to control" });
    for (const part of ["motor-1", "arm-1", "camera-1", "gantry-1"]) {
      await expect(parts).toContainText(part);
    }
    await page.screenshot({ path: "test-results/new-machine-control.png" });
    // The machine open now cannot be deleted from under itself.
    await place(page, "Machines").click();
    await expect(row(page, name)).toHaveAttribute(
      "data-state",
      "connected",
      CONNECTING,
    );
    await expect(
      page.getByRole("button", { name: `Delete ${name}` }),
    ).toHaveCount(0);
  });

  test("lists a machine it made by its name, and opens it again", async ({
    page,
  }) => {
    const name = fresh("rover");
    await engine((link) => link.newMachine(name, "none"));
    await place(page, "Machines").click();

    await row(page, name)
      .getByRole("button", { name: new RegExp(`^${name}`) })
      .click();

    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
      {
        timeout: 20_000,
      },
    );
    await expect(page.getByTestId("sidebar-machine")).toHaveText(name);
  });

  test("deletes a machine it made, once sure", async ({ page }) => {
    const name = fresh("scrap");
    await engine((link) => link.newMachine(name, "none"));
    await place(page, "Machines").click();
    await row(page, name).hover();

    await page.getByRole("button", { name: `Delete ${name}` }).click();

    const question = page.getByRole("group", { name: `Delete ${name}?` });
    await expect(question.getByRole("button", { name: "Keep" })).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(question).toHaveCount(0);
    await expect(row(page, name)).toHaveCount(1);

    await row(page, name).hover();
    await page.getByRole("button", { name: `Delete ${name}` }).click();
    await question.getByRole("button", { name: "Delete", exact: true }).click();

    await expect(row(page, name)).toHaveCount(0);
    const left = await engine((link) => link.madeMachines());
    expect(left.machines.map((m) => m.name)).not.toContain(name);
  });

  test("says why a name will not do", async ({ page }) => {
    await place(page, "Machines").click();
    await page.getByRole("button", { name: "New machine" }).click();

    await page.keyboard.type("../escape");
    await page.keyboard.press("Enter");

    await expect(newMachine(page).getByRole("alert")).toHaveText(
      "a machine's name starts with a letter or a digit",
    );
  });

  test("goes back to the address with Escape", async ({ page }) => {
    await place(page, "Machines").click();
    await page.getByTestId("connect-viam").click();
    await page.getByRole("button", { name: "New machine" }).click();

    await page.keyboard.press("Escape");

    await expect(newMachine(page)).toHaveCount(0);
    await expect(page.getByLabel("Machine address")).toBeFocused();
  });

  /** Opens the machine this app made called `name` from the home screen. */
  async function openMade(page: Page, name: string) {
    await place(page, "Machines").click();
    await row(page, name)
      .getByRole("button", { name: new RegExp(`^${name}`) })
      .click();
    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
      { timeout: 20_000 },
    );
  }
  const configuration = (page: Page) =>
    page.getByRole("complementary", { name: "Configuration" });

  test("adds a component by its kind, which the machine has once saved", async ({
    page,
  }) => {
    const name = fresh("empty");
    await engine((link) => link.newMachine(name, "none"));
    await openMade(page, name);
    await place(page, "Configure").click();
    const panel = configuration(page);
    await expect(panel.getByText("None yet.")).toBeVisible();

    await panel.getByRole("button", { name: "Add component" }).click();
    const form = panel.getByRole("form", { name: "Add component" });
    await expect(form.getByLabel("Kind")).toBeFocused();
    await chooseIn(form.getByLabel("Kind"), "servo");
    // Ready to add as it is: viam-server's fake, named for its kind.
    await expect(form.getByLabel("Model")).toHaveValue("fake");
    await expect(form.getByLabel("Name")).toHaveValue("servo-1");
    await page.screenshot({ path: "test-results/add-component.png" });
    await form.getByRole("button", { name: "Add", exact: true }).click();

    await expect(
      panel.getByRole("list", { name: "Components in the file" }),
    ).toHaveText(/servo-1\s*servo · fake/);
    await expect(panel.getByLabel("Configuration file")).toHaveValue(
      /"api": "rdk:component:servo"/,
    );
    await expect(page.getByTestId("config-said")).toHaveText("Not saved yet");
    await panel.getByRole("button", { name: "Save", exact: true }).click();

    // viam-server builds it, and there is something to control.
    await expect(place(page, "Control")).toBeVisible({ timeout: 20_000 });
  });

  test("says why a component's name will not do", async ({ page }) => {
    const name = fresh("names");
    await engine((link) => link.newMachine(name, "simulated"));
    await openMade(page, name);
    await place(page, "Configure").click();
    const panel = configuration(page);
    await panel.getByRole("button", { name: "Add component" }).click();
    const form = panel.getByRole("form", { name: "Add component" });

    await form.getByLabel("Name").fill("motor-1");
    await form.getByRole("button", { name: "Add", exact: true }).click();

    await expect(form.getByRole("alert")).toHaveText(
      "Something is called motor-1 already",
    );
  });

  test("takes a component out, which the machine lets go once saved", async ({
    page,
  }) => {
    const name = fresh("trim");
    await engine((link) => link.newMachine(name, "simulated"));
    await openMade(page, name);
    await place(page, "Configure").click();
    const panel = configuration(page);
    const listed = panel.getByRole("list", { name: "Components in the file" });
    await expect(listed).toContainText("servo-1");

    await listed.getByRole("button", { name: "Remove servo-1" }).click();

    await expect(listed).not.toContainText("servo-1");
    await panel.getByRole("button", { name: "Save", exact: true }).click();
    await expect
      .poll(
        async () =>
          (await engine((link) => link.machine())).resources.map((r) => r.name),
        { timeout: 20_000 },
      )
      .not.toContain("servo-1");
  });

  test("keeps each version of the configuration, to compare and put back", async ({
    page,
  }) => {
    const name = fresh("history");
    await engine((link) => link.newMachine(name, "none"));
    await openMade(page, name);
    await place(page, "Configure").click();
    const panel = configuration(page);
    await panel.getByRole("button", { name: "Add component" }).click();
    const form = panel.getByRole("form", { name: "Add component" });
    await chooseIn(form.getByLabel("Kind"), "servo");
    await form.getByRole("button", { name: "Add", exact: true }).click();
    await panel.getByRole("button", { name: "Save", exact: true }).click();
    await expect(place(page, "Control")).toBeVisible({ timeout: 20_000 });

    await panel.getByText("History", { exact: true }).click();

    const versions = panel.getByRole("list", { name: "Versions" });
    await expect(versions.getByRole("button")).toHaveText([
      /Saved here$/,
      /Found in the file$/,
    ]);
    // The newest is what the file holds now, so the one before it is shown.
    await expect(versions.getByRole("button").nth(1)).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    // Putting it back takes the servo out. The diff draws in a shadow root, which
    // the locator reaches into.
    await expect(
      panel
        .getByTestId("version-diff")
        .locator('[data-line-type="change-deletion"]')
        .filter({ hasText: "servo-1" })
        .first(),
    ).toBeVisible();
    await page.screenshot({ path: "test-results/config-history.png" });
    // The newest is the same as the editor: there is nothing to put back.
    await versions.getByRole("button").nth(0).click();
    await expect(panel.getByTestId("version-same")).toBeVisible();
    await expect(
      panel.getByRole("button", { name: "Put back in the editor" }),
    ).toBeDisabled();

    await versions.getByRole("button").nth(1).click();
    await panel.getByRole("button", { name: "Put back in the editor" }).click();

    await expect(panel.getByLabel("Configuration file")).not.toHaveValue(
      /servo/,
    );
    await expect(page.getByTestId("config-said")).toHaveText("Not saved yet");
    await panel.getByRole("button", { name: "Save", exact: true }).click();
    await expect(place(page, "Control")).toHaveCount(0, { timeout: 20_000 });
  });

  test("makes a machine from the command palette", async ({ page }) => {
    const palette = page.getByRole("dialog", { name: "Search or run" });
    await page.keyboard.press("Meta+k");
    await expect(palette.getByRole("combobox")).toBeFocused();
    await page.keyboard.type("new machine");
    await expect(palette.getByRole("option", { selected: true })).toHaveText(
      "New machine",
    );

    await page.keyboard.press("Enter");

    await atHome(page);
    await expect(newMachine(page).getByLabel("Name")).toBeFocused();
  });
});

test.describe("machines started elsewhere, with Disrupt's access service", () => {
  // viam-server started by the test, not by the app, as one on a robot would be,
  // with Disrupt's module beside it and its log written to a file.
  const PORT = 18089;
  const ADDRESS = `localhost:${PORT}`;
  const ROOT = path.resolve(__dirname, "../../..");
  const MODULE = path.join(ROOT, "target/robot-module/disrupt-robot-access");
  let viamServer: ChildProcess | null = null;
  let configFile = "";

  test.beforeAll(async () => {
    execFileSync("go", ["build", "-o", MODULE, "."], {
      cwd: path.join(ROOT, "modules/robot"),
      stdio: "inherit",
    });
    const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-access-"));
    configFile = path.join(dir, "viam.json");
    writeFileSync(
      configFile,
      JSON.stringify(
        {
          network: { bind_address: ADDRESS },
          modules: [
            { type: "local", name: "disrupt", executable_path: MODULE },
          ],
          services: [
            {
              name: "disrupt",
              api: "rdk:service:generic",
              model: "disrupt:robot:access",
            },
          ],
          components: SENSOR_ONLY,
        },
        null,
        2,
      ),
    );
    viamServer = spawn(
      "viam-server",
      ["-config", configFile, "-log-file", path.join(dir, "viam.log")],
      { stdio: "ignore" },
    );
    await expect.poll(() => listening(PORT), { timeout: 30_000 }).toBe(true);
  });

  test.afterAll(() => {
    viamServer?.kill("SIGTERM");
  });

  async function connectHere(page: Page) {
    await connect(page, ADDRESS);
    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
    );
    await page.keyboard.press("Escape");
  }

  test("show the machine's log, read through the service", async ({ page }) => {
    await connectHere(page);

    await place(page, "Logs").click();

    const entries = page.getByRole("list", { name: "Log entries" });
    await expect(
      entries
        .locator("li")
        .filter({ hasText: "sensor1" })
        .first()
        .getByTestId("log-level"),
    ).toBeVisible({ timeout: 15_000 });
    await page.screenshot({ path: "test-results/access-logs.png" });
  });

  test("edit the machine's configuration through the service", async ({
    page,
  }) => {
    await connectHere(page);
    await place(page, "Configure").click();
    const panel = page.getByRole("complementary", { name: "Configuration" });
    await expect(page.getByTestId("config-path")).toHaveText(configFile);

    await panel.getByRole("button", { name: "Add component" }).click();
    const form = panel.getByRole("form", { name: "Add component" });
    await chooseIn(form.getByLabel("Kind"), "servo");
    await form.getByRole("button", { name: "Add", exact: true }).click();
    await panel.getByRole("button", { name: "Save", exact: true }).click();

    await expect(place(page, "Control")).toBeVisible({ timeout: 20_000 });
    expect(readFileSync(configFile, "utf8")).toContain("servo-1");
  });

  test("say on Connect what the service serves", async ({ page }) => {
    await connectHere(page);

    await place(page, "Connect").click();

    await expect(page.getByTestId("connect-access")).toContainText(configFile);
  });

  test("say on Connect how to serve them on a machine without it", async ({
    page,
  }) => {
    await connect(page, MACHINE);
    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
    );
    await page.keyboard.press("Escape");

    await place(page, "Connect").click();

    await expect(page.getByTestId("connect-no-access")).toContainText(
      "-log-file",
    );
    await expect(place(page, "Logs")).toHaveCount(0);
    await expect(place(page, "Configure")).toHaveCount(0);
  });
});

test.describe("code for Viam's SDKs on Connect", () => {
  // Building and running Go code against the whole SDK takes a while the first time.
  test.describe.configure({ timeout: 300_000 });

  /** The code Connect shows in `language`, as it is copied. */
  async function shownCode(page: Page, language: "Python" | "Go") {
    await place(page, "Connect").click();
    await page.getByText(language, { exact: true }).click();
    const code = page.getByTestId("sdk-code");
    await expect(code).toHaveAttribute("data-language", language.toLowerCase());
    return (await code.getAttribute("data-code")) ?? "";
  }

  test("reach a machine that takes no key, in Python and in Go", async ({
    page,
  }) => {
    await connect(page, MACHINE);
    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
    );
    await page.keyboard.press("Escape");

    const python = await shownCode(page, "Python");
    // Coloured by Shiki once its code arrives; the text is in the diff's shadow root.
    await expect(
      page.getByTestId("sdk-code").getByText("RobotClient.at_address").first(),
    ).toBeVisible();
    await page.screenshot({ path: "test-results/connect-code.png" });
    const go = await shownCode(page, "Go");

    expect(runPython(python)).toContain("rdk:component:motor/motor1");
    expect(gofmtProblems(go)).toBe("");
    expect(runGo(go)).toContain("rdk:component:motor/motor1");
  });

  test("reach a machine that takes a key, which is never shown", async ({
    page,
  }) => {
    await engine((link) =>
      link.connectMachine(LOCKED, { id: "e2e-key-id", key: "e2e-secret" }),
    );
    await page.reload();
    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
    );

    const python = await shownCode(page, "Python");
    const go = await shownCode(page, "Go");

    for (const code of [python, go]) {
      expect(code).toContain('"e2e-key-id"');
      expect(code).not.toContain("e2e-secret");
    }
    const key = { VIAM_API_KEY: "e2e-secret" };
    expect(runPython(python, key)).toContain("rdk:component:sensor/sensor1");
    expect(gofmtProblems(go)).toBe("");
    expect(runGo(go, key)).toContain("rdk:component:sensor/sensor1");
  });
});

test.describe("a shell on the machine", () => {
  const SHELL = {
    name: "shell",
    api: "rdk:service:shell",
    model: "rdk:builtin:builtin",
  };
  const MOTOR = {
    name: "motor1",
    api: "rdk:component:motor",
    model: "rdk:builtin:fake",
  };

  /** A machine with viam-server's shell service and `components`. */
  function shellFile(components: object[] = SENSOR_ONLY): string {
    const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-"));
    const file = path.join(dir, "machine.json");
    writeFileSync(
      file,
      JSON.stringify(
        {
          network: { bind_address: "localhost:18085" },
          services: [SHELL],
          components,
        },
        null,
        2,
      ),
    );
    return file;
  }

  const shellButton = (page: Page) =>
    page.getByRole("button", { name: "Shell", exact: true });
  const drawer = (page: Page) => page.getByRole("region", { name: "Shell" });
  /** What the terminal shows, as text. */
  const screen = (page: Page) =>
    page.getByTestId("terminal").locator(".xterm-rows");
  /** What the app puts at the start of the line where the typing goes. */
  const CHEVRON = "❯";
  /** The arrow between parts of the prompt's bar, from the app's own font. */
  const ARROW = "\u{E0B0}";

  /** The colour the terminal shows the last chevron in, as [red, green, blue]. */
  async function chevronColour(page: Page): Promise<number[]> {
    const colour = await screen(page)
      .locator("span", { hasText: CHEVRON })
      .last()
      .evaluate((span) => getComputedStyle(span).color);
    return (colour.match(/\d+/g) ?? []).slice(0, 3).map(Number);
  }

  /** Runs `file`, shows the shell, and waits for its prompt. */
  async function openShell(page: Page, file: string) {
    await run(page, file);
    await page.keyboard.press("Escape");
    await shellButton(page).click();
    await expect(drawer(page)).toBeVisible();
    await expect(screen(page)).toContainText(CHEVRON, { timeout: 15_000 });
  }

  test("run what is typed, and keep the shell going between pages and while hidden", async ({
    page,
  }) => {
    await openShell(page, shellFile());

    // The keyboard is in the terminal once it opens. The sum is the shell's own work,
    // so this is its output, not what was typed.
    await page.keyboard.type("echo dis$((1+1))rupt");
    await page.keyboard.press("Enter");
    await expect(screen(page)).toContainText("dis2rupt");
    await expect(page.getByTestId("shell-running")).toBeVisible();
    await page.screenshot({ path: "test-results/shell.png" });

    await page.keyboard.press("Control+Backquote");
    await expect(drawer(page)).toBeHidden();
    await expect(shellButton(page)).toBeFocused();
    await expect(page.getByTestId("shell-running")).toBeVisible();
    await place(page, "Logs").click();
    await page.keyboard.press("Control+Backquote");

    await expect(drawer(page)).toBeVisible();
    await expect(screen(page)).toContainText("dis2rupt");
    await page.keyboard.type("echo again$((2+2))");
    await page.keyboard.press("Enter");
    await expect(screen(page)).toContainText("again4");
  });

  test("say in each prompt who and where the shell is, its git, the time, and how the last command ended", async ({
    page,
  }) => {
    await openShell(page, shellFile());
    const host = execFileSync("uname", ["-n"]).toString().trim().split(".")[0];

    await expect(screen(page)).toContainText(`${userInfo().username}@${host}`);
    await expect(screen(page)).toContainText(/\d\d:\d\d:\d\d/);
    // Nothing of the setup typed into the shell shows.
    await expect(screen(page)).not.toContainText("__d");
    const [red, green] = await chevronColour(page);
    expect(green).toBeGreaterThan(red);

    await page.keyboard.type(
      'cd "$(mktemp -d)" && git init -q -b robot && echo 1 > a && git add a',
    );
    await page.keyboard.press("Enter");
    await expect(screen(page)).toContainText(`${ARROW} robot* ${ARROW}`);
    await page.keyboard.type("false");
    await page.keyboard.press("Enter");
    await expect(screen(page)).toContainText("exit 1");
    const [redAfter, greenAfter] = await chevronColour(page);
    expect(redAfter).toBeGreaterThan(greenAfter);
    await drawer(page).screenshot({ path: "test-results/shell-prompt.png" });

    // Nor is it in the shell's history, which ends with what was typed. That history
    // is the person's own, kept between shells.
    await page.keyboard.type(
      "echo \"setup $(history | grep -c pri[n]tf), last $(history 2 | sed -n '1s/^ *[0-9]* *//p')\"",
    );
    await page.keyboard.press("Enter");
    await expect(screen(page)).toContainText("setup 0, last false");
  });

  test("draw the prompt's shapes from the app's font, each one character wide", async ({
    page,
  }) => {
    await openShell(page, shellFile());

    const widths = await page.evaluate(async () => {
      const face = [...document.fonts].find(
        (each) => each.family.replaceAll('"', "") === "Disrupt Prompt",
      );
      await face?.loaded;
      const pen = document.createElement("canvas").getContext("2d");
      if (!pen) return null;
      pen.font = '12px "Geist Mono Variable"';
      const cell = pen.measureText("W").width;
      pen.font = '12px "Disrupt Prompt"';
      return {
        loaded: face?.status,
        cell,
        shapes: [..."\u{E0B6}\u{E0B0}\u{E0B4}❯"].map(
          (shape) => pen.measureText(shape).width,
        ),
      };
    });

    expect(widths?.loaded).toBe("loaded");
    expect(widths?.cell).toBeCloseTo(7.2, 1);
    for (const width of widths?.shapes ?? []) {
      expect(width).toBeCloseTo(widths?.cell ?? 0, 2);
    }
  });

  test("end a shell and what runs in it, say so, and start another with Return", async ({
    page,
  }) => {
    await openShell(page, shellFile());
    await page.keyboard.type("sleep 300");
    await page.keyboard.press("Enter");

    await drawer(page).getByRole("button", { name: "End shell" }).click();

    await expect(screen(page)).toContainText(
      "The shell was ended. Press Return for a new shell.",
    );
    await expect(page.getByTestId("shell-running")).toBeHidden();
    await expect(
      drawer(page).getByRole("button", { name: "New shell" }),
    ).toBeVisible();

    await page.getByTestId("terminal").click();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("shell-running")).toBeVisible();
    await page.keyboard.type("echo dis$((1+1))rupt");
    await page.keyboard.press("Enter");
    await expect(screen(page)).toContainText("dis2rupt");
  });

  test("keep what the shell showed when the machine is lost, and say so", async ({
    page,
  }) => {
    const file = shellFile();
    await openShell(page, file);
    await page.keyboard.type("echo dis$((1+1))rupt");
    await page.keyboard.press("Enter");
    await expect(screen(page)).toContainText("dis2rupt");

    // As a crash or a pulled cable would.
    execFileSync("pkill", ["-9", "-f", file]);

    await expect(screen(page)).toContainText(
      "Lost the machine, and the shell with it. Press Return for a new shell.",
      { timeout: 15_000 },
    );
    // Still there once the app knows the machine is gone.
    await expect(machineButton(page)).not.toHaveAttribute(
      "data-state",
      "connected",
      { timeout: 15_000 },
    );
    await expect(screen(page)).toContainText("dis2rupt");
    await expect(page.getByTestId("shell-running")).toBeHidden();
  });

  test("start with the shell hidden on another machine", async ({ page }) => {
    await openShell(page, shellFile());

    await switchTo(page, MACHINE);

    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
      { timeout: 20_000 },
    );
    await expect(machineButton(page)).toHaveText(MACHINE);
    await expect(shellButton(page)).toHaveAttribute("aria-expanded", "false");
    await expect(drawer(page)).toBeHidden();
    // No shell runs on this one yet.
    await expect(page.getByTestId("shell-running")).toBeHidden();
  });

  test("leave Stop to the app while typing in the shell", async ({ page }) => {
    await openShell(page, shellFile([MOTOR]));
    await expect(page.getByRole("button", { name: /^Stop/ })).toBeVisible();
    await page.getByTestId("terminal").click();

    await page.keyboard.press("Meta+Period");

    await expect(page.getByTestId("stop-said")).toHaveText("Stopped");
  });

  test("add viam-server's shell service to a machine Disrupt runs without one", async ({
    page,
  }) => {
    const file = machineFile(18085);
    await run(page, file);
    await page.keyboard.press("Escape");
    await shellButton(page).click();
    await expect(page.getByTestId("no-shell")).toContainText(
      "This machine runs no shell service.",
    );
    await page.screenshot({ path: "test-results/no-shell.png" });

    await drawer(page)
      .getByRole("button", { name: "Add the shell service" })
      .click();

    await expect(screen(page)).toContainText(CHEVRON, { timeout: 15_000 });
    expect(JSON.parse(readFileSync(file, "utf8")).services).toEqual([SHELL]);
    await page.getByTestId("terminal").click();
    await page.keyboard.type("echo dis$((1+1))rupt");
    await page.keyboard.press("Enter");
    await expect(screen(page)).toContainText("dis2rupt");
  });

  test("say what to add to a machine whose configuration Disrupt cannot change", async ({
    page,
  }) => {
    await connect(page, MACHINE);
    await page.keyboard.press("Escape");
    await shellButton(page).click();

    await expect(page.getByTestId("no-shell")).toContainText(
      "This app changes the configuration only of a machine it runs",
    );
    await expect(page.getByTestId("no-shell").locator("code")).toHaveText(
      JSON.stringify(SHELL),
    );
    await expect(
      drawer(page).getByRole("button", { name: "Add the shell service" }),
    ).toHaveCount(0);
  });

  test("show and hide the shell from the command palette, even from inside it", async ({
    page,
  }) => {
    await run(page, shellFile());
    await page.keyboard.press("Escape");

    await page.keyboard.press("Meta+k");
    await page.keyboard.type("show shell");
    await page.keyboard.press("Enter");

    await expect(drawer(page)).toBeVisible();
    await expect(screen(page)).toContainText(CHEVRON, { timeout: 15_000 });
    await page.getByTestId("terminal").click();
    await page.keyboard.press("Meta+k");
    await page.keyboard.type("hide shell");
    await page.keyboard.press("Enter");
    await expect(drawer(page)).toBeHidden();
  });
});

test.describe("a machine that goes out of reach", () => {
  // A viam-server of the test's own, killed as a robot drops off the network.
  const PORT = 18126;
  const ADDRESS = `localhost:${PORT}`;
  let server: ChildProcess | null = null;

  test.beforeAll(async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-reach-"));
    const file = path.join(dir, "machine.json");
    writeFileSync(
      file,
      configText(PORT, [
        {
          name: "motor1",
          api: "rdk:component:motor",
          model: "rdk:builtin:fake",
        },
      ]),
    );
    server = spawn("viam-server", ["-config", file], { stdio: "ignore" });
    await expect.poll(() => listening(PORT), { timeout: 30_000 }).toBe(true);
  });

  test.afterAll(async () => {
    server?.kill("SIGTERM");
    await engine((link) => link.disconnectMachine());
  });

  test("keeps Stop while the machine is lost, and says a stop cannot reach it", async ({
    page,
  }) => {
    await connect(page, ADDRESS);
    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
    );
    await page.keyboard.press("Escape");

    server?.kill("SIGKILL");

    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "reconnecting",
      { timeout: 15_000 },
    );
    await expect(page.getByRole("button", { name: /^Stop/ })).toBeVisible();
    await page.keyboard.press("Meta+Period");
    await expect(page.getByTestId("stop-said")).toHaveText(
      `Could not stop: ${ADDRESS} cannot be reached and may still be moving. ` +
        "viam-server stops only what this app moved, 2000 ms after losing it",
    );
    // However long the words, Stop stays where it was, ready to press again.
    await expect(page.getByRole("button", { name: /^Stop/ })).toBeInViewport({
      ratio: 1,
    });
    await page.screenshot({ path: "test-results/stop-out-of-reach.png" });
  });
});

test.describe("a machine with a remote part", () => {
  // The remote part is a viam-server of the test's own, so a Stop on the main part,
  // which reaches it, never stops what other tests are moving on the fixture machine.
  const REMOTE_PORT = 18090;
  const REMOTE = `localhost:${REMOTE_PORT}`;
  let remote: ChildProcess | null = null;

  test.beforeAll(async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-remote-"));
    const file = path.join(dir, "remote.json");
    writeFileSync(
      file,
      configText(REMOTE_PORT, [
        {
          name: "motor1",
          api: "rdk:component:motor",
          model: "rdk:builtin:fake",
        },
        {
          name: "sensor1",
          api: "rdk:component:sensor",
          model: "rdk:builtin:fake",
        },
      ]),
    );
    remote = spawn("viam-server", ["-config", file], { stdio: "ignore" });
    await expect
      .poll(() => listening(REMOTE_PORT), { timeout: 30_000 })
      .toBe(true);
  });

  test.afterAll(() => {
    remote?.kill("SIGTERM");
  });

  /** A configuration for the main part on 18085, with a sensor and `remotes`. */
  function mainFile(remotes: object[]): string {
    const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-"));
    const file = path.join(dir, "machine.json");
    writeFileSync(
      file,
      JSON.stringify(
        {
          network: { bind_address: "localhost:18085" },
          components: SENSOR_ONLY,
          remotes,
        },
        null,
        2,
      ),
    );
    return file;
  }

  const partsPanel = (page: Page) =>
    page.getByRole("region", { name: "Remote parts" });

  /** The newest value the engine holds for `name`, read from the main part. */
  async function newestHere(name: string): Promise<number | null> {
    return engine(async (link) => {
      const { signals } = await link.catalog();
      const signal = signals.find(
        (s) => s.source === "localhost:18085" && s.name === name,
      );
      if (!signal) return null;
      const now = BigInt(Date.now()) * 1_000_000n;
      const [reading] = await link.read({
        signals: [signal.id],
        t0Ns: now,
        t1Ns: now,
      });
      return reading.atEnd?.value ?? null;
    });
  }

  test("list a remote part on Configure with its address, once it is reached", async ({
    page,
  }) => {
    await run(
      page,
      mainFile([{ name: "arm-pi", address: REMOTE, prefix: "arm-" }]),
    );
    await page.keyboard.press("Escape");

    await place(page, "Configure").click();

    const row = partsPanel(page).locator('[data-remote="arm-pi"]');
    await expect(row).toHaveAttribute("data-state", "ready", {
      timeout: 20_000,
    });
    await expect(row).toContainText(`${REMOTE} · names start arm-`);
    await page.screenshot({ path: "test-results/remote-parts.png" });
  });

  test("offer a remote part's components on Control, saying which part has each", async ({
    page,
  }) => {
    await run(
      page,
      mainFile([{ name: "arm-pi", address: REMOTE, prefix: "arm-" }]),
    );
    await page.keyboard.press("Escape");

    await place(page, "Control").click();

    const list = page.getByRole("list", { name: "Components to control" });
    await expect(list.locator('[data-row="arm-motor1"]')).toContainText(
      "arm-pi",
      { timeout: 20_000 },
    );
    await expect(list.locator('[data-row="arm-motor1"]')).toContainText(
      "motor",
    );
    await page.screenshot({ path: "test-results/remote-part-control.png" });
  });

  test("say when two parts have a component of the same name", async ({
    page,
  }) => {
    // No prefix, and both have a sensor called sensor1.
    await run(page, mainFile([{ name: "arm-pi", address: REMOTE }]));
    await page.keyboard.press("Escape");

    await place(page, "Configure").click();

    await expect(
      partsPanel(page).getByRole("list", {
        name: "Components two parts share",
      }),
    ).toContainText(
      "Two parts have a sensor called sensor1, and only one of them can be reached.",
      { timeout: 20_000 },
    );
    await page.screenshot({ path: "test-results/remote-parts-clash.png" });
  });

  test("add a remote part on Configure, which the machine reaches once saved", async ({
    page,
  }) => {
    await run(page, mainFile([]));
    await page.keyboard.press("Escape");
    await place(page, "Configure").click();
    const parts = partsPanel(page);

    await parts.getByRole("button", { name: "Add remote part" }).click();
    const form = parts.getByRole("form", { name: "Add remote part" });
    await expect(form.getByLabel("Name")).toBeFocused();
    await form.getByLabel("Name").fill("arm-pi");
    await form.getByLabel("Address").fill(REMOTE);
    await form.getByLabel("Prefix").fill("arm-");
    await form.getByRole("button", { name: "Add", exact: true }).click();
    await expect(page.getByLabel("Configuration file")).toHaveValue(
      /"remotes": \[\s*\{\s*"name": "arm-pi"/,
    );
    await page.getByRole("button", { name: "Save", exact: true }).click();

    await expect(parts.locator('[data-remote="arm-pi"]')).toHaveAttribute(
      "data-state",
      "ready",
      { timeout: 20_000 },
    );
  });

  test("stop a remote part's motor with Stop", async ({ page }) => {
    await run(
      page,
      mainFile([{ name: "arm-pi", address: REMOTE, prefix: "arm-" }]),
    );
    await page.keyboard.press("Escape");
    await place(page, "Control").click();
    await page
      .getByRole("list", { name: "Components to control" })
      .locator('[data-row="arm-motor1"]')
      .click({ timeout: 20_000 });
    await field(page, "Power").fill("35");
    await field(page, "Power").press("Enter");
    await expect.poll(() => newestHere("arm-motor1/power")).toBe(0.35);

    // The header's Stop, not the motor's own.
    await page.keyboard.press("Meta+Period");

    await expect(page.getByTestId("stop-said")).toHaveText("Stopped");
    await expect.poll(() => newestHere("arm-motor1/power")).toBe(0);
  });
});

test.describe("a machine with Disrupt's sampler", () => {
  // viam-server started by the test, with Disrupt's module reading a sensor of the
  // machine's own clock on the machine, 1,000 times a second.
  const PORT = 18091;
  const ADDRESS = `localhost:${PORT}`;
  const ROOT = path.resolve(__dirname, "../../..");
  const MODULE = path.join(ROOT, "target/robot-module/disrupt-robot-sampler");
  let viamServer: ChildProcess | null = null;

  test.beforeAll(async () => {
    execFileSync("go", ["build", "-o", MODULE, "."], {
      cwd: path.join(ROOT, "modules/robot"),
      stdio: "inherit",
    });
    const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-sampler-"));
    const configFile = path.join(dir, "viam.json");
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
              name: "clock1",
              api: "rdk:component:sensor",
              model: "disrupt:sim:clock",
            },
          ],
          services: [
            {
              name: "sampler",
              api: "rdk:service:generic",
              model: "disrupt:robot:sampler",
              attributes: { components: ["clock1"], rate_hz: 1000 },
            },
          ],
        },
        null,
        2,
      ),
    );
    viamServer = spawn("viam-server", ["-config", configFile], {
      stdio: "ignore",
    });
    await expect.poll(() => listening(PORT), { timeout: 30_000 }).toBe(true);
  });

  test.afterAll(() => {
    viamServer?.kill("SIGTERM");
  });

  test("say the machine's components are read and timed on it, and keep each reading", async ({
    page,
  }) => {
    await connect(page, ADDRESS);
    await expect(machineButton(page)).toHaveAttribute(
      "data-state",
      "connected",
    );

    await expect(page.getByTestId("machine-sampling")).toHaveText(
      "Read on the machine 1,000 times a second, and timed there: clock1.",
      { timeout: 20_000 },
    );
    await page.screenshot({ path: "test-results/machine-sampling.png" });

    // A second's worth of the clock's readings, each stamped with the time it says.
    const second = async () =>
      engine(async (link) => {
        const { signals } = await link.catalog();
        const signal = signals.find(
          (s) => s.source === ADDRESS && s.name === "clock1/unix_ms",
        );
        if (!signal) return 0;
        const now = BigInt(Date.now()) * 1_000_000n;
        const [reading] = await link.read({
          signals: [signal.id],
          t0Ns: now - 1_500_000_000n,
          t1Ns: now - 500_000_000n,
        });
        return reading.summary?.count ?? 0;
      });
    await expect.poll(second, { timeout: 15_000 }).toBeGreaterThan(600);
  });
});
