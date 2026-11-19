import { existsSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { frameCount } from "./helpers";
import { HOLD_FILE, HOLD_SOCKET } from "./hold-engine";
import { McpAgent, said } from "./mcp-agent";

/**
 * After the operator presses Stop, agents may look but not move until the operator
 * allows them again. The engine these tests have to themselves runs its own fake
 * machine on port 18102 and keeps the hold in a file of its own.
 */

const ENGINE = { url: "ws://127.0.0.1:4789", token: "hold" };
const PAGE = "/?port=4789&token=hold";

test.describe.configure({ mode: "serial" });

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

/** A fake machine for these tests alone, run by their engine. */
function machineFile(): string {
  const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-hold-machine-"));
  const file = path.join(dir, "machine.json");
  writeFileSync(
    file,
    JSON.stringify({
      network: { bind_address: "localhost:18102" },
      components: [
        {
          name: "motor1",
          api: "rdk:component:motor",
          model: "rdk:builtin:fake",
        },
      ],
    }),
  );
  return file;
}

const power = (power: number) => ({
  component: "motor1",
  command: { do: "motor_power", power },
});

const hold = (page: Page) => page.getByTestId("agent-hold");

test.beforeAll(async () => {
  await engine(async (link) => {
    await link.runMachine(machineFile());
    await expect
      .poll(async () => (await link.machine()).state, { timeout: 30_000 })
      .toBe("connected");
  });
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine());
});

let agent: McpAgent;

test.beforeEach(async ({ page }) => {
  await engine(async (link) => {
    await link.allowAgents();
    // A rule that lets moves through without asking: only the hold refuses them.
    await link.setRule("move", "allow");
  });
  agent = await McpAgent.connect(HOLD_SOCKET);
  await page.goto(`${PAGE}#/timeline`);
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
});

test.afterEach(async () => {
  agent.close();
  // The operator's own controls are never held.
  await engine((link) => link.control("motor1", { do: "stop" }));
});

test("hold agents' moves after Stop until the operator allows them again", async ({
  page,
}) => {
  await page.getByRole("button", { name: /^Stop\b/ }).click();

  await expect(page.getByTestId("stop-said")).toHaveText("Stopped");
  await expect(hold(page)).toBeVisible();
  await expect(hold(page).getByRole("heading")).toHaveText(
    "Agents may look but not move",
  );
  await expect(hold(page)).toContainText("You pressed Stop at");
  await expect(page.getByTestId("agent-hold-since")).toHaveText(
    /^\d{2}:\d{2}:\d{2}\.\d{3}$/,
  );
  const since = (await engine((link) => link.agents())).heldSinceNs;
  expect(since).not.toBeNull();
  expect(existsSync(HOLD_FILE), "the hold is kept to outlast the app").toBe(
    true,
  );

  const refused = await agent.call("control", power(0.5));
  expect(refused.isError).toBe(true);
  const unix = `${(since ?? 0n) / 1_000_000_000n}.${String(((since ?? 0n) / 1_000n) % 1_000_000n).padStart(6, "0")}`;
  expect(said(refused)).toBe(
    `Not done: the operator pressed Stop at ${unix} (Unix seconds), and agents may not move anything until the operator allows them again. Looking still works.`,
  );
  const looked = await agent.call("machine");
  expect(looked.isError, said(looked)).toBeFalsy();
  await page.screenshot({ path: "test-results/agent-hold.png" });

  await hold(page)
    .getByRole("button", { name: "Allow agents to move" })
    .click();

  await expect(hold(page)).toHaveCount(0);
  await expect.poll(() => existsSync(HOLD_FILE)).toBe(false);
  const moved = await agent.call("control", power(0.5));
  expect(moved.isError, said(moved)).toBeFalsy();
});

test("show the hold and its end on the timeline, as the operator's", async ({
  page,
}) => {
  await page.getByRole("button", { name: /^Stop\b/ }).click();
  await expect(hold(page)).toBeVisible();
  await agent.call("control", power(0.5));
  await hold(page)
    .getByRole("button", { name: "Allow agents to move" })
    .click();
  await expect(hold(page)).toHaveCount(0);

  await page.getByRole("button", { name: "Agents", exact: true }).click();

  const calls = page.getByRole("list", { name: "Agent calls" });
  const held = calls.locator('li[data-kind="hold"]').last();
  await expect(held).toContainText("You");
  await expect(held).toContainText("Hold agents' moves after Stop");
  await expect(held).toContainText("Held");
  const refused = calls.locator('li[data-state="refused"]').last();
  await expect(refused).toContainText("Run motor1 at");
  await expect(refused).toContainText("Refused by Stop");
  const allowed = calls.locator('li[data-kind="allow"]').last();
  await expect(allowed).toContainText("Allow agents to move again");
  await expect(allowed).toContainText("Allowed again");
  await expect(
    page.getByTestId("agent-marks").locator('span[data-tone="stop"]').first(),
  ).toBeAttached();
  await page.screenshot({ path: "test-results/agent-hold-timeline.png" });
});

test("say the hold on the Agents page when no agent is connected", async ({
  page,
}) => {
  agent.close();
  await expect
    .poll(async () => (await engine((link) => link.agents())).connected)
    .toBe(0);
  await page.getByRole("button", { name: /^Stop\b/ }).click();
  await expect(page.getByTestId("stop-said")).toHaveText("Stopped");

  // With no agent to hold, the hold does not follow the operator around.
  await expect(hold(page)).toHaveCount(0);
  await page.goto(`${PAGE}#/agents`);
  const held = page.getByTestId("agents-held");
  await expect(held).toContainText("You pressed Stop at");
  await expect(held).toContainText("Agents may look but not move.");
  await page.screenshot({ path: "test-results/agents-page-held.png" });

  await held.getByRole("button", { name: "Allow agents to move" }).click();

  await expect(held).toHaveCount(0);
  expect((await engine((link) => link.agents())).heldSinceNs).toBeNull();
});
