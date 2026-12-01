import { type ChildProcess, spawn } from "node:child_process";
import { expect, type Page, test } from "@playwright/test";
import { addPanel, BridgeProxy, connectBridge, needsRos } from "./live-helpers";

/**
 * The topic list's rates on foxglove_bridge on ROS 2: it takes every light topic to
 * know its rate, and no camera, video or cloud, which only a panel takes. Taking every
 * camera of a bridge to count it starved video shown from the same bridge
 * (`docs/learnings.md`, 2026-12-01). The camera here is published by the test itself,
 * with `ros2 topic pub` in the ROS 2 container, under a name of the run's own.
 */

/** Publishes a 2 × 2 picture on `topic` ten times a second for `seconds`. */
function publishPicture(topic: string, seconds: number): ChildProcess {
  const picture =
    "{header: {frame_id: camera}, height: 2, width: 2, encoding: rgb8, step: 6, data: [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255]}";
  return spawn(
    "docker",
    [
      "exec",
      "disrupt-ros-jazzy-1",
      "bash",
      "-lc",
      `source /opt/ros/jazzy/setup.bash && timeout ${seconds} ros2 topic pub -r 10 ${topic} sensor_msgs/msg/Image "${picture}"`,
    ],
    { stdio: "ignore" },
  );
}

const row = (page: Page, topic: string) =>
  page
    .getByTestId("bridge-topics")
    .locator(`[data-testid="topic-row"][data-topic="${topic}"]`);

test.describe("on foxglove_bridge", () => {
  needsRos();
  let proxy: BridgeProxy;
  let publisher: ChildProcess | null = null;
  test.beforeAll(async () => {
    proxy = await BridgeProxy.start();
  });
  test.afterAll(async () => {
    await proxy.cut();
  });
  test.afterEach(() => {
    publisher?.kill();
    publisher = null;
  });

  test("the topic list takes a light topic's rate and a camera's only while a panel shows it", async ({
    page,
  }) => {
    const camera = `/e2e_rates_${Date.now()}/image`;
    publisher = publishPicture(camera, 60);
    await connectBridge(page, proxy.url);

    // A light topic is taken for its rate as soon as the list is open.
    const pose = row(page, "/fixture/pose").getByTestId("topic-rate");
    await expect(pose).toHaveText(/^\d+\.\d Hz$/, { timeout: 10_000 });

    // The camera is listed, and its rate is not taken: a quiet dash that says why.
    const rate = row(page, camera).getByTestId("topic-rate");
    await expect(rate).toHaveText("—", { timeout: 15_000 });
    await expect(rate).toHaveAttribute(
      "title",
      /^Rate not taken: pictures are taken only while a panel shows them/,
    );
    // And it stays so: the list never takes it, so it never shows a rate.
    for (let i = 0; i < 6; i++) {
      await page.waitForTimeout(500);
      await expect(rate).toHaveText("—");
    }

    // A panel that shows the camera takes it, so its rate costs nothing more.
    await addPanel(page, "Image");
    const field = page.getByTestId("path-start").getByTestId("path-field");
    await field.fill(camera);
    await field.press("Enter");
    await expect(page.getByTestId("image-canvas")).toBeVisible({
      timeout: 10_000,
    });
    await expect(rate).toHaveText(/^\d+\.\d Hz$/, { timeout: 10_000 });
    await expect(rate).toHaveAttribute("title", /messages received$/);
    await page.screenshot({ path: "test-results/live-topic-rates.png" });

    // Closed, the panel lets the camera go, and the dash comes back.
    await page.getByTestId("panel-more").click();
    await page.getByTestId("panel-close").click();
    await expect(page.getByTestId("image-panel")).toHaveCount(0);
    await expect(rate).toHaveText("—", { timeout: 10_000 });
  });
});
