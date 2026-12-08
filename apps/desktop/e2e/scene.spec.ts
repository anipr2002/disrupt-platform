import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import viam from "../src/lib/scene/fixtures/scene-machine.poses.json";
import { fixed } from "../src/lib/scene/pose-text";
import { frameCount, sceneAt, sceneTrack, traceView, treeRow } from "./helpers";

/**
 * The Scene page, against a real viam-server with a fake UR5e arm on a table, a
 * gripper on its end, a camera on a stand and a ball on the table
 * (`fixtures/scene-machine.json`), through an engine these tests have to themselves:
 * moving the arm changes what every other test on that engine would see.
 *
 * The poses checked are viam-server's own answers for the same arm positions
 * (`fixtures/capture-scene-poses.py`), so what the page shows is what the machine says.
 */

const ENGINE = { url: "ws://127.0.0.1:4786", token: "scene" };
const MACHINE = "localhost:18100";

test.describe.configure({ mode: "serial" });

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

/** Moves the fake arm's joints, in degrees from the base out. */
const moveArm = (positions: number[]) =>
  engine((link) => link.control("arm1", { do: "arm_joints", positions }));

const [atZero, bent] = viam.cases;

test.beforeEach(async ({ page }) => {
  await moveArm(atZero.joints).catch(() => {
    // Not connected yet: the arm starts at zero anyway.
  });
  await engine((link) => link.disconnectMachine());
  await page.goto("/?port=4786&token=scene&viam=1#/");
  await page.evaluate(() => localStorage.clear());
  await page.reload();
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine());
});

const scene = (page: Page) => page.getByTestId("scene");
const frames = (page: Page) => page.getByTestId("scene-frames");
const value = (page: Page, name: string) =>
  page.getByTestId("scene-pose").locator(`[data-value="${name}"]`);

/** The sidebar's link to the open machine's Scene page. */
const scenePage = (page: Page) =>
  page
    .getByRole("navigation", { name: "Places" })
    .getByRole("link", { name: "Scene", exact: true });

/** Connects to the scene machine and opens its Scene page. */
async function openScene(page: Page) {
  // The home screen opens on a ROS bridge; this machine is a viam-server.
  await page.getByTestId("connect-viam").click();
  await page.getByLabel("Machine address").fill(MACHINE);
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect
    .poll(() => frameCount(page), { timeout: 30_000 })
    .toBeGreaterThan(0);
  await expect(scenePage(page)).toBeVisible({ timeout: 30_000 });
  await scenePage(page).click();
  // three.js is fetched the first time the page is shown, and a dev server builds it
  // on that first request, which takes a while on a busy computer.
  await expect(scene(page)).toBeVisible({ timeout: 30_000 });
  await expect(treeRow(page, "gripper1")).toBeVisible();
}

/** The names of the frames the World tree lists, in order. */
const frameNames = (page: Page) =>
  frames(page)
    .locator('[role="treeitem"][data-id^="f:"]')
    .evaluateAll((rows) => rows.map((row) => row.getAttribute("aria-label")));

/** Expects the selected frame's position to be viam-server's `pose`, to a hundredth of a millimetre. */
async function expectPosition(
  page: Page,
  pose: { x?: number; y?: number; z?: number },
) {
  await expect(value(page, "x")).toHaveText(fixed(pose.x ?? 0, 2));
  await expect(value(page, "y")).toHaveText(fixed(pose.y ?? 0, 2));
  await expect(value(page, "z")).toHaveText(fixed(pose.z ?? 0, 2));
}

test("lists every part with a frame, from the world outwards", async ({
  page,
}) => {
  await openScene(page);

  await expect
    .poll(() => frameNames(page))
    .toEqual(["world", "cam1", "table", "arm1", "gripper1", "ball"]);
  await expect(page.getByTestId("scene-canvas")).toBeVisible();
  await page.screenshot({ path: "test-results/scene-page.png" });
});

test("shows a selected frame's exact pose, as viam-server gives it", async ({
  page,
}) => {
  await openScene(page);
  await moveArm(bent.joints);

  await treeRow(page, "gripper1").click();

  await expect(page.getByTestId("scene-selected-name")).toHaveText("gripper1");
  await expectPosition(page, bent.poses.gripper1);
  await expect(value(page, "o_x")).toHaveText(fixed(bent.poses.gripper1.oX, 4));
  await expect(value(page, "theta")).toHaveText(
    fixed(bent.poses.gripper1.theta, 2),
  );
  await page.screenshot({ path: "test-results/scene-selected.png" });
});

test("picks a frame by clicking its shape", async ({ page }) => {
  await openScene(page);
  const canvas = page.getByTestId("scene-view");
  // The view starts looking at the middle of everything, and the table is under it.
  const box = await canvas.boundingBox();
  if (!box) throw new Error("no canvas");

  // Somewhere on the canvas is the table; find it by trying a column of points.
  for (let y = box.height * 0.55; y < box.height * 0.95; y += 15) {
    await canvas.click({ position: { x: box.width / 2, y } });
    const picked = await page
      .getByTestId("scene-selected-name")
      .textContent()
      .catch(() => null);
    if (picked === "table") break;
  }
  await expect(page.getByTestId("scene-selected-name")).toHaveText("table");
  await expectPosition(page, atZero.poses.table);
});

test("draws the obstacles a world state store reports, while live", async ({
  page,
}) => {
  await openScene(page);

  // viam-server's fake store holds a box, a sphere and a capsule, and a box that moves.
  // Among the layers' lines, beside one about the fake camera, which has no lens.
  await expect(
    page.getByTestId("scene-layer-line").filter({ hasText: "obstacles" }),
  ).toHaveText("4 obstacles reported by world");
  await page.screenshot({ path: "test-results/scene-obstacles.png" });
});

test("measures the distance between two frames", async ({ page }) => {
  await openScene(page);

  await treeRow(page, "table").click();
  await treeRow(page, "ball").click({ modifiers: ["Shift"] });

  // The ball sits 100, 100 and 70 mm from the table's origin.
  await expect(page.getByTestId("scene-distance-row")).toContainText(
    "table to ball",
  );
  await expect(page.getByTestId("scene-distance")).toHaveText(
    fixed(Math.hypot(100, 100, 70), 2),
  );
});

test("turns, moves and resets the view from the keyboard, at once", async ({
  page,
}) => {
  await openScene(page);
  const view = page.getByTestId("scene-view");
  await expect(view).toHaveAttribute("data-orbit", /\d/);
  const orbit = async () =>
    ((await view.getAttribute("data-orbit")) ?? "").split(" ").map(Number);
  const [azimuth, elevation, distance, ...target] = await orbit();
  await view.focus();

  // Each key moves the view by its whole step on the next frame drawn, not over time.
  await page.keyboard.press("ArrowLeft");
  await expect
    .poll(async () => (await orbit())[0])
    .toBeCloseTo(azimuth + 15, 3);
  await page.keyboard.press("ArrowUp");
  await expect
    .poll(async () => (await orbit())[1])
    .toBeCloseTo(elevation - 15, 3);
  await page.keyboard.press("+");
  await expect
    .poll(async () => (await orbit())[2])
    .toBeCloseTo(distance / 1.25, 2);
  await page.keyboard.press("Shift+ArrowRight");
  await expect
    .poll(async () => (await orbit())[3])
    .not.toBeCloseTo(target[0], 1);

  await page.keyboard.press("0");
  await expect.poll(orbit).toEqual([azimuth, elevation, distance, ...target]);
});

test("shares the timeline's moment, and scrubs through the machine's history", async ({
  page,
}) => {
  await openScene(page);
  await treeRow(page, "gripper1").click();
  await expectPosition(page, atZero.poses.gripper1);
  const moment = page.getByTestId("scene-moment");
  // Long enough at zero to go back to, then bent.
  await page.waitForTimeout(2000);
  const movedNs = BigInt(Date.now()) * 1_000_000n;
  await moveArm(bent.joints);

  // Live, the scene shows the arm as it is now.
  await expect(moment).toHaveAttribute("data-live", "true");
  await expect(page.getByTestId("scene-time-live")).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await expectPosition(page, bent.poses.gripper1);

  // Scrubbed to a second before the move, the arm as it was then, and how far back.
  await sceneAt(page, movedNs - 1_000_000_000n);
  await expectPosition(page, atZero.poses.gripper1);
  await expect(page.getByTestId("scene-behind")).toHaveText(/^−\d+\.\d\d s$/);
  await page.screenshot({ path: "test-results/scene-scrubbed.png" });
  const scrubbed = await moment.getAttribute("data-t-ns");

  // The timeline opens on the same moment, paused there, and so does the Scene again.
  await page
    .getByRole("navigation", { name: "Places" })
    .getByRole("link", { name: "Timeline" })
    .click();
  await expect(traceView(page)).toBeVisible();
  await expect(page.getByRole("button", { name: "Live" })).toHaveAttribute(
    "aria-pressed",
    "false",
  );
  await scenePage(page).click();
  await expect(moment).toHaveAttribute("data-t-ns", scrubbed ?? "");
  await treeRow(page, "gripper1").click();
  await expectPosition(page, atZero.poses.gripper1);

  // A tenth of a second on from the keyboard, then back to live with End.
  await sceneTrack(page).focus();
  await page.keyboard.press("ArrowRight");
  await expect(moment).toHaveAttribute(
    "data-t-ns",
    String(BigInt(scrubbed ?? "0") + 100_000_000n),
  );
  await page.keyboard.press("End");
  await expect(moment).toHaveAttribute("data-live", "true");
  await expectPosition(page, bent.poses.gripper1);
});

test("plays the scene back from a recording, as it was", async ({ page }) => {
  await openScene(page);
  const recordings = page.getByTestId("recordings");
  await recordings.click();
  await page.getByLabel("Name of the recording").fill("scene run");
  await page.getByRole("button", { name: "Record", exact: true }).click();
  await expect(recordings).toHaveAttribute("data-recording", "named");
  // At zero for a while, then bent for a while.
  await page.waitForTimeout(1500);
  await moveArm(bent.joints);
  await page.waitForTimeout(1500);
  await page.getByRole("button", { name: "End recording" }).click();
  await expect(recordings).not.toHaveAttribute("data-recording", "named");
  // Back to zero live, so the recording is all that can show the arm bent.
  await moveArm(atZero.joints);

  await page
    .getByRole("button", { name: "Play back scene run" })
    .first()
    .click();
  await expect(page.getByTestId("playback")).toContainText("Playing back");
  await expect(scenePage(page)).toBeVisible();
  await scenePage(page).click();
  await treeRow(page, "gripper1").click();

  // At the recording's end, the arm as it was then.
  await expect(page.getByTestId("scene-moment")).toHaveAttribute(
    "data-live",
    "false",
  );
  await expectPosition(page, bent.poses.gripper1);
  await page.screenshot({ path: "test-results/scene-playback.png" });

  // At its start, as it was before it moved.
  await sceneTrack(page).focus();
  await page.keyboard.press("Home");
  await expectPosition(page, atZero.poses.gripper1);
});

test("is not offered for a machine whose parts have no frames", async ({
  page,
}) => {
  await page.getByTestId("connect-viam").click();
  await page.getByLabel("Machine address").fill("localhost:18080");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect
    .poll(() => frameCount(page), { timeout: 30_000 })
    .toBeGreaterThan(0);
  await expect(
    page
      .getByRole("navigation", { name: "Places" })
      .getByRole("link", { name: "Timeline" }),
  ).toBeVisible();

  await expect(scenePage(page)).toHaveCount(0);
});
