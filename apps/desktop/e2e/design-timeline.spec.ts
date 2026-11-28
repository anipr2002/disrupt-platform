import { expect, type Page, test } from "@playwright/test";

// The timeline mock-up (src/app/design/timeline) has made-up data and no engine
// behind it. These check that what it draws is on screen where the data says, and
// that the mouse and Foxglove's keys move it. The size the desktop window opens at.
test.use({ viewport: { width: 1440, height: 900 } });

const PLAYHEAD = "14:02:52.340";

/** The canvas pixel at time `tMs` (from the run's start), halfway down row `rowId`. */
async function pixelAt(page: Page, rowId: string, tMs: number) {
  return page.evaluate(
    ({ rowId, tMs }) => {
      const canvas = document.querySelector<HTMLCanvasElement>(
        '[data-testid="timeline-canvas"]',
      );
      const row = document.querySelector(`[data-track="${rowId}"]`);
      const ctx = canvas?.getContext("2d");
      if (!canvas || !row || !ctx) throw new Error("no canvas or row");
      const box = canvas.getBoundingClientRect();
      const rowBox = row.getBoundingClientRect();
      const start = Number(canvas.dataset.viewStart);
      const span = Number(canvas.dataset.viewSpan);
      const dpr = canvas.width / box.width;
      const x = ((tMs - start) / span) * box.width;
      const y = rowBox.top + rowBox.height / 2 - box.top;
      const [, , , alpha] = ctx.getImageData(
        Math.round(x * dpr),
        Math.round(y * dpr),
        1,
        1,
      ).data;
      return alpha;
    },
    { rowId, tMs },
  );
}

/** Where the view starts and how long it is. */
async function view(page: Page) {
  const canvas = page.getByTestId("timeline-canvas");
  return {
    start: Number(await canvas.getAttribute("data-view-start")),
    span: Number(await canvas.getAttribute("data-view-span")),
  };
}

test.beforeEach(async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto("/design/timeline");
  await expect(page.getByRole("heading", { name: "Timeline" })).toBeAttached();
  await expect(page.getByTestId("playhead")).toHaveText(PLAYHEAD);
  expect(errors).toEqual([]);
});

test("shows every topic as a track under one playhead", async ({
  page,
}, info) => {
  for (const id of [
    "a:/camera/front/image_raw",
    "a:/camera/wrist/compressed",
    "a:/odom",
    "a:/joint_states",
    "a:/rosout",
    "a:events",
    "a:/points",
    "a:/tf",
    "b:/joint_states",
  ]) {
    await expect(page.locator(`[data-track="${id}"]`)).toBeVisible();
  }
  expect(await page.getByTestId("track").count()).toBeGreaterThanOrEqual(19);
  await expect(page.getByTestId("playhead-time")).toHaveText(PLAYHEAD);
  await page.screenshot({ path: info.outputPath("design-timeline.png") });

  // A clip is drawn where the topic had messages, and nothing where it went quiet.
  expect(await pixelAt(page, "a:/camera/front/image_raw", 20_000)).toBe(255);
  expect(await pixelAt(page, "a:/camera/front/image_raw", 26_000)).toBe(0);
  expect(await pixelAt(page, "a:/odom", 60_000)).toBe(255);
  expect(await pixelAt(page, "a:/odom", 64_800)).toBe(0);
  // The compared run never stopped.
  expect(await pixelAt(page, "b:/odom", 64_800)).toBe(255);
});

test("moves the playhead by Foxglove's keys, at once", async ({ page }) => {
  const time = page.getByTestId("playhead-time");

  await page.keyboard.press("ArrowRight");
  await expect(time).toHaveText("14:02:52.440");
  await page.keyboard.press("Shift+ArrowRight");
  await expect(time).toHaveText("14:02:52.450");
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(time).toHaveText("14:02:51.950");
  await page.keyboard.press("ArrowLeft");
  await expect(time).toHaveText("14:02:51.850");
  await expect(page.getByTestId("playhead")).toHaveText("14:02:51.850");

  await page.keyboard.press("Home");
  await expect(time).toHaveText("14:02:00.000");
  await page.keyboard.press("End");
  await expect(time).toHaveText("14:03:30.000");
});

test("plays and pauses on Space, and changes speed on Shift with the arrows", async ({
  page,
}) => {
  const time = page.getByTestId("playhead-time");
  await page.keyboard.press("Shift+ArrowUp");
  await expect(page.getByRole("button", { name: "2×" })).toBeVisible();

  await page.keyboard.press(" ");
  await expect(page.getByRole("button", { name: "Pause" })).toBeVisible();
  await expect(time).not.toHaveText(PLAYHEAD);
  await page.keyboard.press(" ");
  await expect(page.getByRole("button", { name: "Play" })).toBeVisible();
  const paused = await time.textContent();
  await page.waitForTimeout(200);
  await expect(time).toHaveText(paused ?? "");
});

test("zooms around the pointer with Command and scroll", async ({ page }) => {
  const canvas = page.getByTestId("timeline-canvas");
  const box = await canvas.boundingBox();
  if (!box) throw new Error("no canvas");
  const before = await view(page);
  const x = box.width * 0.3;
  const under = before.start + (x / box.width) * before.span;

  await page.mouse.move(box.x + x, box.y + 200);
  await page.keyboard.down("Meta");
  await page.mouse.wheel(0, -400);
  await page.keyboard.up("Meta");

  await expect
    .poll(async () => (await view(page)).span)
    .toBeLessThan(before.span);
  const after = await view(page);
  // The pointer lands on a whole pixel, so the time under it is kept to within one.
  const onePixel = before.span / box.width;
  expect(
    Math.abs(after.start + (x / box.width) * after.span - under),
  ).toBeLessThan(onePixel);
});

test("selects a range by dragging along the ruler", async ({ page }) => {
  await page.getByRole("button", { name: "Clear the range" }).click();
  await expect(page.getByText("Range")).toHaveCount(0);

  const box = await page.getByTestId("timeline-canvas").boundingBox();
  if (!box) throw new Error("no canvas");
  const { start, span } = await view(page);
  const xAt = (t: number) => box.x + ((t - start) / span) * box.width;
  await page.mouse.move(xAt(10_000), box.y + 14);
  await page.mouse.down();
  await page.mouse.move(xAt(15_000), box.y + 14, { steps: 5 });
  await page.mouse.up();

  await expect(page.getByText("Range")).toBeVisible();
  const length = await page
    .getByText("Range")
    .locator("xpath=following-sibling::span[1]")
    .textContent();
  expect(Number.parseFloat(length ?? "")).toBeCloseTo(5, 0);
});

test("outlines the selected track and offers what to do with it", async ({
  page,
}) => {
  const odom = page.locator('[data-track="a:/odom"]');
  await odom.getByRole("button").click();

  await expect(odom).toHaveAttribute("data-selected", "true");
  await expect(page.locator("[data-selected]")).toHaveCount(1);
  await expect(
    page.getByRole("button", { name: "Raw messages" }),
  ).toBeVisible();
});

test("slides the compared recording by dragging its tracks", async ({
  page,
}) => {
  const header = page.locator('[data-track="b"]');
  await expect(header).toContainText("+1.500 s");
  const track = page.locator('[data-track="b:/odom"] [data-zone="track"]');
  const box = await track.boundingBox();
  if (!box) throw new Error("no track");

  await page.mouse.move(box.x + 400, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + 300, box.y + box.height / 2, { steps: 5 });
  await page.mouse.up();

  await expect(header).not.toContainText("+1.500 s");
});

test("collapses into a thin playback bar that the keys still drive", async ({
  page,
}, info) => {
  await page.getByRole("button", { name: "Hide tracks" }).click();

  await expect(page.getByTestId("playback-strip")).toBeVisible();
  await expect(page.getByTestId("track")).toHaveCount(0);
  await page.keyboard.press("ArrowRight");
  await expect(page.getByTestId("playhead-time")).toHaveText("14:02:52.440");
  await page.screenshot({
    path: info.outputPath("design-timeline-collapsed.png"),
  });

  await page.getByRole("button", { name: "Tracks" }).click();
  await expect(page.getByTestId("timeline-canvas")).toBeVisible();
});
