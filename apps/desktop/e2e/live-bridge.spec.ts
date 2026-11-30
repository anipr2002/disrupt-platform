import { readFileSync } from "node:fs";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import {
  addPanel,
  BridgeProxy,
  connectBridge,
  freePort,
  needsRos,
  PAGE,
} from "./live-helpers";

/**
 * foxglove_bridge on ROS 2 in the app, through a proxy of each test's own
 * (`live-helpers.ts`), so each starts on an empty dashboard and can lose the bridge
 * without the shared containers noticing. The fixture node publishes `/fixture/greeting`
 * and `/fixture/pose` at 10 Hz and answers `/fixture/set_flag`.
 */

needsRos();

let proxy: BridgeProxy;
test.beforeEach(async () => {
  proxy = await BridgeProxy.start();
});
test.afterEach(async () => {
  await proxy.cut();
});

/** The opacity the page draws an element with, its ancestors' included. */
const drawnOpacity = (page: Page, testId: string) =>
  page.getByTestId(testId).evaluate((element) => {
    let opacity = 1;
    for (let at: Element | null = element; at; at = at.parentElement)
      opacity *= Number(getComputedStyle(at).opacity);
    return opacity;
  });

test("an address where nothing answers says so, and connects once corrected", async ({
  page,
}) => {
  const port = await freePort();
  const nowhere = `ws://127.0.0.1:${port}`;
  await page.goto(PAGE);
  await page.getByTestId("connect-bridge").click();
  await page.getByTestId("bridge-address").fill(nowhere);
  await page.getByTestId("bridge-connect").click();

  const unreached = page.getByTestId("source-unreached");
  await expect(unreached).toBeVisible({ timeout: 15_000 });
  await expect(unreached.getByRole("heading")).toHaveText(
    `Nothing answers at 127.0.0.1:${port}`,
  );
  await expect(page.getByTestId("source-cause")).not.toBeEmpty();
  await expect(page.getByTestId("source-trying")).not.toBeEmpty();
  // Nothing on it looks live: no dashboard behind it, and no Stop.
  await expect(page.getByTestId("dashboard-grid")).toHaveCount(0);
  await expect(page.getByTestId("live")).not.toHaveAttribute(
    "data-state",
    "connected",
  );
  await page.screenshot({ path: "test-results/live-unreached.png" });

  // The address corrected where it is shown.
  const address = page.getByTestId("source-address");
  await expect(address).toHaveValue(`127.0.0.1:${port}`);
  const retry = page.getByTestId("source-retry");
  await expect(retry).toHaveText("Try now");
  await address.fill(proxy.url);
  await expect(retry).toHaveText("Connect");
  await retry.click();
  await expect(page.getByTestId("live")).toHaveAttribute(
    "data-state",
    "connected",
    { timeout: 15_000 },
  );
  await expect(page.getByTestId("bridge-state")).toContainText(
    `127.0.0.1:${proxy.port}`,
  );
  await expect(unreached).toHaveCount(0);
});

test("a bridge lost dims its panels under a band saying when, and comes back by itself", async ({
  page,
}) => {
  test.setTimeout(90_000);
  await connectBridge(page, proxy.url);
  await page.getByTestId("dashboard-suggestion").first().click();
  await expect(page.getByTestId("dashboard-panel")).toHaveCount(1);
  expect(await drawnOpacity(page, "dashboard-grid")).toBe(1);

  await proxy.cut();
  const lost = page.getByTestId("source-lost");
  await expect(lost).toBeVisible({ timeout: 15_000 });
  await expect(lost).toContainText(`Lost 127.0.0.1:${proxy.port}`);
  await expect(lost).toContainText(/at \d{2}:\d{2}:\d{2}/);
  await expect(lost.getByTestId("source-stop-trying")).toBeVisible();
  // What it last sent stays, dimmed; the band is not.
  await expect(page.getByTestId("dashboard-panel")).toHaveCount(1);
  expect(await drawnOpacity(page, "dashboard-grid")).toBeCloseTo(0.6, 2);
  expect(await drawnOpacity(page, "source-lost")).toBe(1);
  await page.screenshot({ path: "test-results/live-lost.png" });

  await proxy.restore();
  await expect(lost).toHaveCount(0, { timeout: 30_000 });
  await expect(page.getByTestId("live")).toHaveAttribute(
    "data-state",
    "connected",
  );
  expect(await drawnOpacity(page, "dashboard-grid")).toBe(1);
});

test("Stop trying on a lost bridge goes back to the home screen", async ({
  page,
}) => {
  await connectBridge(page, proxy.url);
  await proxy.cut();
  await page.getByTestId("source-stop-trying").click({ timeout: 15_000 });
  await expect(page.getByTestId("live")).toHaveCount(0);
  await expect(page.getByTestId("bridge-address")).toBeVisible();
});

test("a Topic Graph draws the fixture node and the topics it publishes", async ({
  page,
}) => {
  await connectBridge(page, proxy.url);
  await addPanel(page, "TopicGraph");

  const graph = page.getByTestId("topic-graph");
  const node = graph.locator('g[data-kind="node"][data-label="/fixture"]');
  await expect(node).toHaveCount(1, { timeout: 15_000 });
  for (const topic of ["/fixture/pose", "/fixture/greeting"])
    await expect(
      graph.locator(`g[data-kind="topic"][data-label="${topic}"]`),
    ).toHaveCount(1);
  await expect(page.getByTestId("topic-graph-fit")).toBeVisible();

  // Services are listed under their node only when asked for.
  const services = page.getByTestId("topic-graph-services");
  await expect(services).toHaveAttribute("aria-pressed", "false");
  await expect(graph.getByText("/fixture/set_flag")).toHaveCount(0);
  await services.click();
  await expect(services).toHaveAttribute("aria-pressed", "true");
  await expect(graph.getByText("/fixture/set_flag")).toHaveCount(1);
  await page.screenshot({ path: "test-results/live-topic-graph.png" });
});

test("Publish fills a message from the topic's type, every number at zero", async ({
  page,
}) => {
  await connectBridge(page, proxy.url);
  await addPanel(page, "Publish");

  const field = page.getByTestId("path-start").getByTestId("path-field");
  await field.fill("/fixture/pose");
  await field.press("Enter");
  await expect(page.getByTestId("publish-topic")).toHaveValue("/fixture/pose");

  const message = page.getByRole("textbox", { name: "Message as JSON" });
  await expect
    .poll(async () => JSON.parse(await message.inputValue()), {
      timeout: 10_000,
    })
    .toEqual({
      // Times as the app reads them, `{sec, nsec}`, and a quaternion at no turn.
      header: { stamp: { sec: 0, nsec: 0 }, frame_id: "" },
      pose: {
        position: { x: 0, y: 0, z: 0 },
        orientation: { x: 0, y: 0, z: 0, w: 1 },
      },
    });
  await page.screenshot({ path: "test-results/live-publish.png" });
});

const LAYOUT = path.join(
  __dirname,
  "../../../crates/layouts/fixtures/viam-rover-ros-speed-debug.json",
);

test("a Foxglove layout imported is exported again byte for byte", async ({
  page,
}) => {
  await connectBridge(page, proxy.url);

  await page.getByTestId("dashboard-switcher").click();
  const chooser = page.waitForEvent("filechooser");
  await page.getByTestId("dashboard-import").click();
  await (await chooser).setFiles(LAYOUT);

  const note = page.getByTestId("layout-imported");
  await expect(note).toContainText("Opened viam-rover-ros-speed-debug");
  await expect(page.getByTestId("dashboard-switcher")).toContainText(
    "viam-rover-ros-speed-debug",
  );
  await expect(page.getByTestId("dashboard-panel")).toHaveCount(1);
  await expect(page.getByTestId("plot-panel")).toHaveCount(1);
  await page.screenshot({ path: "test-results/live-layout-imported.png" });

  await page.getByTestId("dashboard-switcher").click();
  const download = page.waitForEvent("download");
  await page.getByTestId("dashboard-export").click();
  const saved = await download;
  expect(saved.suggestedFilename()).toBe("viam-rover-ros-speed-debug.json");
  const written = readFileSync(await saved.path(), "utf8");
  expect(written).toBe(readFileSync(LAYOUT, "utf8"));
});

test("the palette finds a topic and shows it on the dashboard", async ({
  page,
}) => {
  await connectBridge(page, proxy.url);

  await page.keyboard.press("Meta+k");
  const search = page.getByRole("combobox", {
    name: "Search topics, panels and actions",
  });
  await expect(search).toBeFocused();
  await search.fill("fixture/greet");
  const row = page.getByRole("option").first();
  await expect(row).toContainText("/fixture/greeting");
  await page.keyboard.press("Enter");

  await expect(search).toHaveCount(0);
  const raw = page.getByTestId("raw-messages");
  await expect(raw).toHaveCount(1);
  await expect(raw).toContainText("hello from ros 2", {
    timeout: 10_000,
  });
});

test("? opens the keyboard shortcuts, and Escape shuts them", async ({
  page,
}) => {
  await connectBridge(page, proxy.url);
  await page.locator("body").click({ position: { x: 1, y: 1 } });

  await page.keyboard.press("?");
  const sheet = page.getByTestId("shortcuts");
  await expect(sheet).toBeVisible();
  await expect(sheet.getByText("Keyboard shortcuts")).toBeVisible();
  await page.screenshot({ path: "test-results/live-shortcuts.png" });
  await page.keyboard.press("Escape");
  await expect(sheet).toHaveCount(0);
});

test("in a small window the sidebar keeps its icons and a side panel floats over the page", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1100, height: 700 });
  await connectBridge(page, proxy.url);
  await page.getByTestId("dashboard-suggestion").first().click();

  // Only icons, each still named.
  const places = page.getByRole("navigation", { name: "Places" });
  expect((await places.boundingBox())?.width).toBeLessThan(80);
  await expect(places.getByRole("link", { name: "Live" })).toBeVisible();

  const grid = page.getByTestId("dashboard-grid");
  // The topics are open from the start.
  await expect(page.getByRole("button", { name: "Hide topics" })).toBeVisible();
  await expect(page.getByTestId("bridge-topics")).toBeVisible();
  const before = await grid.boundingBox();

  // With the topics open there is no room to push the page aside.
  await page.getByTestId("problems-toggle").click();
  const problems = page.locator('[data-panel="problems"]');
  await expect(problems).toHaveAttribute("data-floating", "true");
  await expect(page.getByTestId("bridge-problems")).toBeVisible();
  expect(await grid.boundingBox()).toEqual(before);
  await page.screenshot({ path: "test-results/live-small-window.png" });
});
