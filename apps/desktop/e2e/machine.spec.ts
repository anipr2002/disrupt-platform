import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { frameCount, plotSignals, signalOption } from "./helpers";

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
  await page.goto("/?port=4782&token=machine");
  // Each test starts from the demo, with no arrangement of plots saved.
  await page.evaluate(() => localStorage.clear());
  await page.reload();
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine());
});

const machineButton = (page: Page) => page.getByTestId("machine");

/** Opens the machine popover, unless it is already open. */
async function openMenu(page: Page) {
  if (!(await page.locator("[data-view]").isVisible())) {
    await machineButton(page).click();
  }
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

  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");
  await expect(machineButton(page)).toHaveText(MACHINE);
});

test("lists what is on the machine, cameras included", async ({ page }) => {
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");

  const components = page.getByRole("list", { name: "Components" });

  await expect(components.getByRole("listitem")).toHaveText([
    /cam1\s*camera/,
    /motor1\s*motor/,
    /imu1\s*movement sensor/,
    /sensor1\s*sensor/,
  ]);
});

test("shows only the machine's signals once connected", async ({ page }) => {
  await connect(page, MACHINE);
  await page.keyboard.press("Escape");

  await expect(signalOption(page, "sensor1/a")).toBeVisible();
  await expect(signalOption(page, "synthetic/0")).toHaveCount(0);
});

test("plots the machine's numbers as they arrive", async ({ page }) => {
  await connect(page, MACHINE);
  await page.keyboard.press("Escape");

  // With nothing saved, the first signals found each get a plot, as for the demo.
  await expect.poll(() => plotSignals(page)).not.toEqual([]);
  const shown = (await plotSignals(page)).flat();
  expect(shown.every((name) => /^(imu1|motor1|sensor1)\//.test(name))).toBe(
    true,
  );
  await expect(page.getByTestId("plot-readout").first()).not.toHaveText("");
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

test("goes back to the demo, and its plots, on disconnecting", async ({
  page,
}) => {
  const demoPlots = await plotSignals(page);
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");

  await openMenu(page);
  await page.getByRole("button", { name: "Disconnect", exact: true }).click();

  await expect(machineButton(page)).toHaveText("Demo signals");
  await expect.poll(() => plotSignals(page)).toEqual(demoPlots);
});

test("keeps showing the machine after the page reloads", async ({ page }) => {
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");

  await page.reload();

  await expect(machineButton(page)).toHaveText(MACHINE);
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

  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");
  await expect(machineButton(page)).toHaveText(LOCKED);
  await expect(signalOption(page, "sensor1/a")).toBeVisible();
});

test("offers the key id used last time when the machine asks again", async ({
  page,
}) => {
  await engine((link) =>
    link.connectMachine(LOCKED, { id: "e2e-key-id", key: "e2e-secret" }),
  );
  await page.reload();
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");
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

test("goes back to the demo when asking for a key is cancelled", async ({
  page,
}) => {
  await engine((link) => link.connectMachine(LOCKED, { id: "x", key: "y" }));
  await page.reload();
  await openMenu(page);

  await page.getByRole("button", { name: "Cancel" }).click();

  await expect(machineButton(page)).toHaveText("Demo signals");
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

  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");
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
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");
  await switchTo(page, MACHINE);
  await expect(machineButton(page)).toHaveText(MACHINE);

  await openMenu(page);
  await page.getByRole("button", { name: "Switch machine" }).click();
  const recent = page.getByRole("list", { name: "Recent machines" });
  await expect(recent).toContainText("with an API key");
  await recent.getByRole("button", { name: new RegExp(`^${LOCKED}`) }).click();

  await expect(machineButton(page)).toHaveText(LOCKED);
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");
});

test("shows what was on a recent machine and when it was used", async ({
  page,
}) => {
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");
  await page.getByRole("button", { name: "Disconnect", exact: true }).click();

  await openMenu(page);

  const row = page
    .getByRole("list", { name: "Recent machines" })
    .getByRole("listitem")
    .filter({ hasText: MACHINE });
  await expect(row).toContainText("cam1, motor1, imu1, sensor1");
  await expect(row).toContainText("just now");
});

test("narrows the recent machines to what is typed", async ({ page }) => {
  await engine((link) =>
    link.connectMachine(LOCKED, { id: "e2e-key-id", key: "e2e-secret" }),
  );
  await page.reload();
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");
  await switchTo(page, MACHINE);
  await expect(machineButton(page)).toHaveText(MACHINE);
  await page.getByRole("button", { name: "Disconnect", exact: true }).click();
  const recent = page.getByRole("list", { name: "Recent machines" });
  await expect(recent.getByRole("listitem")).toHaveCount(2);

  await page.getByLabel("Machine address").fill("motor");

  await expect(recent.getByRole("listitem")).toHaveText([new RegExp(MACHINE)]);
});

test("goes back to the machine from switching", async ({ page }) => {
  await connect(page, MACHINE);
  await page.getByRole("button", { name: "Switch machine" }).click();

  await page.getByRole("button", { name: "Back" }).click();

  await expect(page.getByRole("list", { name: "Components" })).toBeVisible();
});

test("moves from the address field into the recent machines with the arrow keys", async ({
  page,
}) => {
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");
  await page.getByRole("button", { name: "Disconnect", exact: true }).click();
  await openMenu(page);
  await expect(page.getByLabel("Machine address")).toBeFocused();

  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");

  await expect(machineButton(page)).toHaveText(MACHINE);
});

test("never keeps an API key in the page's storage", async ({ page }) => {
  await engine((link) =>
    link.connectMachine(LOCKED, { id: "e2e-key-id", key: "e2e-secret" }),
  );
  await page.reload();
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");

  const stored = await page.evaluate(() => JSON.stringify(localStorage));

  expect(stored).toContain(LOCKED);
  expect(stored).not.toContain("e2e-secret");
});

test("forgets a recent machine when asked", async ({ page }) => {
  await connect(page, MACHINE);
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");
  await page.getByRole("button", { name: "Disconnect", exact: true }).click();
  await openMenu(page);
  const recent = page.getByRole("list", { name: "Recent machines" });
  await recent.getByRole("listitem").filter({ hasText: MACHINE }).hover();

  await recent.getByRole("button", { name: `Forget ${MACHINE}` }).click();

  await expect(recent).toHaveCount(0);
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
