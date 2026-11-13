import { expect, test } from "@playwright/test";

test("the trace panel draws live data from the engine", async ({
  page,
}, info) => {
  const pageErrors: string[] = [];
  page.on("pageerror", (error) => pageErrors.push(error.message));

  await page.goto("/");

  await expect(page.getByTestId("status")).toHaveAttribute(
    "data-status",
    "live",
  );
  await expect
    .poll(async () =>
      Number(await page.getByTestId("hud-frames").textContent()),
    )
    .toBeGreaterThan(30);

  const vertices = await page.getByTestId("hud-vertices").textContent();
  expect(Number(vertices?.replace(/\D/g, ""))).toBeGreaterThan(1_000);

  await page.screenshot({ path: info.outputPath("trace-panel.png") });
  expect(pageErrors).toEqual([]);
});

test("changing the time window keeps frames flowing", async ({ page }) => {
  const frames = async () =>
    Number(await page.getByTestId("hud-frames").textContent());

  await page.goto("/");
  // The readout shows a dash until the first frames arrive.
  await expect.poll(frames).toBeGreaterThan(0);

  await page.getByRole("button", { name: "60 s" }).click();
  const before = await frames();

  await expect.poll(frames).toBeGreaterThan(before + 20);
});
