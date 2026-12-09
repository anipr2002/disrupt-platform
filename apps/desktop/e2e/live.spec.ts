import { connect as tcp } from "node:net";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { SERIES_COLORS } from "../src/lib/workbench/palette";

/**
 * A ROS bridge in the app: foxglove_bridge on ROS 2 Jazzy in the containers of
 * `scripts/ros/` (port 18765, as installed), beside a fixture node publishing
 * `/fixture/greeting` and `/fixture/pose` at 10 Hz. Through an engine of their own
 * (`?port=4810&token=live`, `playwright.live.config.ts`) that keeps dashboards in a
 * folder made fresh for each run. The containers are shared and are not started here;
 * `DISRUPT_SKIP_ROS=1` skips these tests on a computer that cannot run them.
 */

const PAGE = `/?port=${process.env.DISRUPT_LIVE_ENGINE_PORT ?? 4810}&token=live`;
const BRIDGE = "ws://127.0.0.1:18765";
const PATH = "/fixture/pose.pose.position.x";

test.describe.configure({ mode: "serial" });

const reachable = () =>
  new Promise<boolean>((resolve) => {
    const socket = tcp(18765, "127.0.0.1");
    socket.once("connect", () => {
      socket.destroy();
      resolve(true);
    });
    socket.once("error", () => resolve(false));
  });

test.beforeAll(async () => {
  test.skip(!!process.env.DISRUPT_SKIP_ROS, "DISRUPT_SKIP_ROS is set");
  if (!(await reachable())) {
    throw new Error(
      "nothing answers at 127.0.0.1:18765: start the ROS containers with `docker compose -f scripts/ros/compose.yaml up -d --wait`",
    );
  }
});

/** A row of the tree in a Raw Messages panel, by its label. */
const treeRow = (panel: Locator, label: string) =>
  panel.locator('[role="treeitem"]').filter({
    has: panel
      .page()
      .locator("[data-label]", { hasText: new RegExp(`^${label}$`) }),
  });

/** How many pixels of the plot's body are close to `hex`, as a share of its width. */
async function colourShare(page: Page, body: Locator, hex: string) {
  const box = await body.boundingBox();
  if (!box) throw new Error("the plot is not on screen");
  const png = await page.screenshot({ clip: box });
  return page.evaluate(
    async ({ base64, hex }) => {
      const image = new Image();
      image.src = `data:image/png;base64,${base64}`;
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = image.width;
      canvas.height = image.height;
      const context = canvas.getContext("2d");
      if (!context) throw new Error("no 2D context");
      context.drawImage(image, 0, 0);
      const wanted = [1, 3, 5].map((at) =>
        Number.parseInt(hex.slice(at, at + 2), 16),
      );
      const { data } = context.getImageData(0, 0, image.width, image.height);
      let close = 0;
      for (let i = 0; i < data.length; i += 4) {
        const distance =
          Math.abs(data[i] - wanted[0]) +
          Math.abs(data[i + 1] - wanted[1]) +
          Math.abs(data[i + 2] - wanted[2]);
        if (distance < 48) close++;
      }
      return close / image.width;
    },
    { base64: png.toString("base64"), hex },
  );
}

test("a ROS bridge connects, lists its topics, shows a message and plots a field", async ({
  page,
}) => {
  test.setTimeout(90_000);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(PAGE);

  // Connect from the home screen; the page opens on the bridge.
  await page.getByTestId("connect-bridge").click();
  const address = page.getByTestId("bridge-address");
  await expect(address).toHaveValue("ws://localhost:8765");
  await address.fill(BRIDGE);
  await page.getByTestId("bridge-connect").click();
  await expect(page).toHaveURL(/#\/live$/);
  const live = page.getByTestId("live");
  await expect(live).toHaveAttribute("data-state", "connected", {
    timeout: 15_000,
  });
  await expect(page.getByTestId("bridge-state")).toContainText(
    "127.0.0.1:18765",
  );
  await expect(
    page.getByRole("navigation", { name: "Places" }).getByRole("link", {
      name: "Live",
    }),
  ).toHaveAttribute("aria-current", "page");

  // Every topic, with its schema and rate, in the list summoned from the left.
  const topics = page.getByTestId("bridge-topics");
  const pose = topics.locator(
    '[data-testid="topic-row"][data-topic="/fixture/pose"]',
  );
  await expect(pose).toBeVisible({ timeout: 5_000 });
  await expect(pose).toContainText("geometry_msgs/msg/PoseStamped");
  await expect(pose.getByTestId("topic-rate")).toHaveText(/^\d+\.\d Hz$/, {
    timeout: 10_000,
  });
  // Searched, loosely.
  await topics.getByRole("searchbox", { name: "Search topics" }).fill("fxpose");
  await expect(topics.getByTestId("topic-row")).toHaveCount(1);
  await topics.getByRole("searchbox", { name: "Search topics" }).fill("");

  // Its latest message, decoded in Rust, as a tree that keeps arriving.
  await pose.click();
  const raw = page.getByTestId("raw-messages");
  await expect(raw).toHaveCount(1);
  await expect(treeRow(raw, "frame_id")).toContainText('"map"');
  await expect(treeRow(raw, "nsec")).toContainText("2");
  await expect(treeRow(raw, "x").first()).toContainText("1");
  await expect(treeRow(raw, "w")).toContainText("1");
  const received = await raw.getByTestId("raw-received").textContent();
  await expect(raw.getByTestId("raw-received")).not.toHaveText(received ?? "", {
    timeout: 5_000,
  });
  // Folding a message hides what it holds.
  await treeRow(raw, "header").locator("[data-fold]").click();
  await expect(treeRow(raw, "frame_id")).toHaveCount(0);
  await treeRow(raw, "header").locator("[data-fold]").click();
  await expect(treeRow(raw, "frame_id")).toHaveCount(1);

  // A plot of a field, the path completed by Rust as it is typed.
  await page.getByTestId("add-panel").click();
  await page
    .getByTestId("panel-menu")
    .locator('[data-testid="panel-menu-item"][data-type="Plot"]')
    .click();
  const start = page.getByTestId("path-start");
  const field = start.getByTestId("path-field");
  await field.fill("/fixture/po");
  const suggestions = page.getByTestId("path-suggestion");
  await suggestions
    .filter({ hasText: "/fixture/pose" })
    .first()
    .dispatchEvent("pointerdown");
  // A topic taken goes on into its fields.
  await expect(field).toHaveValue("/fixture/pose.");
  await field.press("End");
  await field.pressSequentially("pose.position.");
  await expect(suggestions).toHaveText([/^x/, /^y/, /^z/]);
  // A path that reaches no number says why.
  await field.fill("/fixture/pose.header.frame_id");
  await expect(start.getByTestId("path-problem")).toContainText(
    "a plot needs a number",
  );
  await field.fill(PATH);
  await expect(start.getByTestId("path-problem")).toHaveCount(0);
  await field.press("Enter");

  const plot = page.getByTestId("plot-panel");
  await expect(plot).toHaveCount(1);
  await expect(start).toHaveCount(0);
  // Its line is drawn: the first series colour right across the plot.
  const body = plot.getByTestId("plot-body");
  await expect
    .poll(() => colourShare(page, body, SERIES_COLORS[0]), { timeout: 10_000 })
    .toBeGreaterThan(0.5);
  // As in Foxglove, a live plot with no following width shows everything since it
  // was plotted: past the ten seconds a plot shows before it knows what is held.
  await expect
    .poll(async () => Number(await body.getAttribute("data-span-ns")), {
      timeout: 20_000,
    })
    .toBeGreaterThan(11e9);
  // As in Foxglove, the legend reads the time under the pointer, here near now.
  const area = await body.boundingBox();
  if (!area) throw new Error("the plot is not on screen");
  await page.mouse.move(area.x + area.width * 0.97, area.y + area.height / 2);
  await expect(plot.getByTestId("plot-readout")).toHaveText(/^\s*1(\.0+)?\s*$/);

  // Problems, from the bar's ⋯ menu: this bridge keeps one message per topic.
  await page.getByTestId("source-more").click();
  await page.getByTestId("source-more-problems").click();
  const problems = page.getByTestId("bridge-problems");
  await expect(
    problems.locator('[data-testid="problem"][data-kind="keeps_one"]'),
  ).toContainText("min_qos_depth:=1000", { timeout: 10_000 });

  // Once the panel has slid open and the panels beside it have made room.
  const side = page.locator('[data-panel="problems"]');
  const grid = page.getByTestId("dashboard-grid");
  await expect
    .poll(async () => {
      const [panel, tiles] = [
        await side.boundingBox(),
        await grid.boundingBox(),
      ];
      return panel && tiles && panel.width === 384
        ? tiles.x + tiles.width <= panel.x + 1
        : false;
    })
    .toBe(true);
  await page.screenshot({ path: "test-results/live-bridge.png" });

  // The bridge is listed on the home screen, as machines are, and the dashboard kept.
  await page.getByRole("link", { name: "Machines" }).click();
  const row = page.getByTestId("bridge-row").first();
  await expect(row).toContainText("127.0.0.1:18765");
  await expect(row).toHaveAttribute("data-state", "connected");
  await page.screenshot({ path: "test-results/live-home.png" });
  await row.click();
  await expect(page.getByTestId("raw-messages")).toHaveCount(1);
  await expect(page.getByTestId("plot-panel")).toHaveCount(1);
});

test("every way to start a bridge is listed, and one started under the ROS here opens its topics, and stops", async ({
  page,
}) => {
  test.setTimeout(60_000);
  await page.goto(PAGE);
  await page.getByTestId("connect-bridge").click();

  // This computer's ROS, and each Docker context: OrbStack with a container running
  // ROS to start beside, and a robot over ssh:// that did not answer, saying why.
  // Folded under the form into one line saying what could start one, then opened.
  const list = page.getByTestId("start-bridge");
  const toggle = list.getByTestId("start-bridge-toggle");
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(list.getByTestId("launch-group")).toHaveCount(0);
  await expect(list.getByTestId("start-bridge-summary")).toHaveText(
    "ROS 2 Jazzy here · 1 ROS container in Docker, OrbStack",
    { timeout: 15_000 },
  );
  await page.screenshot({ path: "test-results/start-bridge-folded.png" });
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  const here = list.locator('[data-testid="launch-group"][data-group="here"]');
  const jazzy = here.getByTestId("launch-way").first();
  await expect(jazzy).toContainText("ROS 2 Jazzy");
  const docker = list.locator(
    '[data-testid="launch-group"][data-group="docker:orbstack"]',
  );
  await expect(docker).toContainText("Docker, OrbStack", { timeout: 15_000 });
  await expect(
    docker.locator('[data-way="docker:orbstack:beside:talker"]'),
  ).toContainText("ROS 2 Jazzy, ros:jazzy-ros-base, on robot_default");
  await expect(
    docker.locator('[data-way="docker:orbstack:new"]'),
  ).toContainText("Sees only what runs inside it");
  await expect(
    list
      .locator('[data-testid="launch-group"][data-group="docker:robot"]')
      .getByTestId("launch-group-problem"),
  ).toContainText("Could not resolve hostname robot.invalid");
  await page.screenshot({ path: "test-results/start-bridge-ways.png" });

  // Started, it is connected to and its page opens on the containers' topics.
  await jazzy.getByTestId("launch-way-button").click();
  await expect(page).toHaveURL(/#\/live$/, { timeout: 20_000 });
  await expect(page.getByTestId("live")).toHaveAttribute(
    "data-state",
    "connected",
    { timeout: 15_000 },
  );
  await expect(page.getByTestId("bridge-state")).toContainText("localhost:");
  await expect(
    page
      .getByTestId("bridge-topics")
      .locator('[data-testid="topic-row"][data-topic="/fixture/pose"]'),
  ).toBeVisible({ timeout: 10_000 });
  await page.screenshot({ path: "test-results/started-here.png" });

  // Back home, the ways are open on their own and its row says where it runs, with
  // what it printed a press away.
  await page.goto(PAGE);
  await page.getByTestId("connect-bridge").click();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await expect(list.getByTestId("start-bridge-summary")).toContainText(
    "Runs on ROS 2 Jazzy",
  );
  await expect(jazzy).toHaveAttribute("data-state", "running");
  const words = jazzy.getByTestId("launch-way-words");
  await expect(words).toContainText(
    /^Runs at ws:\/\/localhost:\d+\. It stops when Disrupt does/,
  );
  await jazzy.getByRole("button", { name: "Show its output" }).click();
  await expect(jazzy.getByTestId("launch-way-output")).toContainText(
    "Server listening on port",
  );

  // Stopped, it offers to start again and nothing answers where it listened.
  const port = Number(
    /localhost:(\d+)/.exec((await words.textContent()) ?? "")?.[1],
  );
  await jazzy.getByTestId("launch-way-button").click();
  await expect(jazzy.getByTestId("launch-way-button")).toHaveText("Start");
  await expect(jazzy).toHaveAttribute("data-state", "idle");
  await expect
    .poll(
      () =>
        new Promise<boolean>((resolve) => {
          const socket = tcp(port, "127.0.0.1");
          socket.once("connect", () => {
            socket.destroy();
            resolve(true);
          });
          socket.once("error", () => resolve(false));
        }),
      { timeout: 5_000 },
    )
    .toBe(false);
});

test("a bridge started beside a container running ROS opens its topics", async ({
  page,
}) => {
  test.setTimeout(60_000);
  await page.goto(PAGE);
  await page.getByTestId("connect-bridge").click();
  await page.getByTestId("start-bridge-toggle").click();
  const beside = page.locator(
    '[data-testid="launch-way"][data-way="docker:orbstack:beside:talker"]',
  );
  await beside.getByTestId("launch-way-button").click({ timeout: 15_000 });
  await expect(page).toHaveURL(/#\/live$/, { timeout: 20_000 });
  await expect(
    page
      .getByTestId("bridge-topics")
      .locator('[data-testid="topic-row"][data-topic="/fixture/pose"]'),
  ).toBeVisible({ timeout: 15_000 });
  await page.goto(PAGE);
  await page.getByTestId("connect-bridge").click();
  await expect(beside).toHaveAttribute("data-state", "running");
  await expect(beside).toContainText("Beside talker");
  await page.screenshot({ path: "test-results/start-bridge-beside.png" });
  await beside.getByTestId("launch-way-button").click();
  await expect(beside).toHaveAttribute("data-state", "idle");
});
