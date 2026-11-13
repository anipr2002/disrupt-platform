import { expect, test } from "@playwright/test";
import { openPlot, plotSignals, plots } from "./helpers";

test.describe("what surrounds the plots", () => {
  test("names what the app is connected to", async ({ page }) => {
    await openPlot(page);

    await expect(page.getByTestId("machine")).toHaveText("Demo signals");
  });

  test("shows the frame rate and keeps the other diagnostics out of the way", async ({
    page,
  }) => {
    await openPlot(page);

    await expect(page.getByTestId("hud-fps")).toBeVisible();
    await expect(page.getByTestId("hud-roundtrip")).toBeHidden();
  });

  test("shows the other diagnostics when the frame rate is pressed", async ({
    page,
  }) => {
    await openPlot(page);

    await page.getByRole("button", { name: /frames a second/ }).click();

    await expect(page.getByTestId("hud-roundtrip")).toBeVisible();
    await expect(page.getByTestId("hud-roundtrip")).toHaveText(/ms$/);
  });

  test("hides them again when it is pressed a second time", async ({
    page,
  }) => {
    await openPlot(page);
    const toggle = page.getByRole("button", { name: /frames a second/ });
    await toggle.click();

    await toggle.click();

    await expect(page.getByTestId("hud-roundtrip")).toBeHidden();
  });
});

test.describe("small buttons", () => {
  test("can be pressed from just above their visible edge", async ({
    page,
  }) => {
    await openPlot(page);
    const remove = plots(page)
      .nth(1)
      .getByRole("button", { name: "Remove plot" });
    const box = await remove.boundingBox();
    if (!box) throw new Error("the button is not on screen");

    await page.mouse.click(box.x + box.width / 2, box.y - 4);

    expect(await plotSignals(page)).toHaveLength(3);
  });

  test("do not take presses meant for their neighbour", async ({ page }) => {
    await openPlot(page);
    const second = plots(page).nth(1);
    const down = await second
      .getByRole("button", { name: "Move plot down" })
      .boundingBox();
    if (!down) throw new Error("the button is not on screen");

    // The right-hand edge of "Move plot down" sits beside "Remove plot".
    await page.mouse.click(down.x + down.width - 1, down.y + down.height / 2);

    expect((await plotSignals(page)).map((names) => names[0])).toEqual([
      "synthetic/0",
      "synthetic/2",
      "synthetic/1",
      "synthetic/3",
    ]);
  });
});

test.describe("the diagnostics", () => {
  test("say how long each frame's work takes", async ({ page }) => {
    await openPlot(page);

    await page.getByRole("button", { name: /frames a second/ }).click();

    await expect(page.getByTestId("hud-work")).toHaveText(
      /^\d+\.\d ms, p95 \d+\.\d ms$/,
    );
  });

  test("say how old the newest sample is when it is drawn", async ({
    page,
  }) => {
    await openPlot(page);
    const hud = page.locator("footer");

    // Positive, since a sample cannot be drawn before it is taken, and well under a
    // quarter of a second on this computer with the engine beside it.
    await expect
      .poll(async () => Number(await hud.getAttribute("data-age-p50")))
      .toBeGreaterThan(0);
    expect(Number(await hud.getAttribute("data-age-p50"))).toBeLessThan(250);
  });
});
