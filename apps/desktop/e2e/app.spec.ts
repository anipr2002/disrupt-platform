import { expect, type Page, test } from "@playwright/test";
import { frameCount } from "./helpers";

/**
 * The app around the pages: it opens on its machines, a sidebar leads everywhere, and
 * the place shown lives in the address. Against the demo engine's sine waves, with no
 * machine connected; what changes with one is in `machine.spec.ts`.
 */

const sidebar = (page: Page) =>
  page.getByRole("navigation", { name: "Places" });
const place = (page: Page, name: string) =>
  sidebar(page).getByRole("link", { name, exact: true });
const title = (page: Page, name: string) =>
  page.getByRole("heading", { name, level: 1 });
const machines = (page: Page) => page.getByRole("list", { name: "Machines" });

test.beforeEach(async ({ page }) => {
  await page.goto("/");
  // Nothing remembered: no machines known, no plots arranged.
  await page.evaluate(() => localStorage.clear());
  await page.reload();
});

test("opens on the machines, ready to type an address", async ({ page }) => {
  await expect(title(page, "Machines")).toBeVisible();
  await expect(place(page, "Machines")).toHaveAttribute("aria-current", "page");
  await expect(page.getByLabel("Machine address")).toBeFocused();
  // With nothing known, the demo is there to try the app on.
  await expect(machines(page).getByRole("listitem")).toHaveText([
    /^Demo signals\s*Made-up signals, to try the app on$/,
  ]);
  // No plots until a machine is opened.
  await expect(page.getByTestId("trace-view")).toHaveCount(0);
  await page.screenshot({ path: "test-results/home.png" });
});

test("lists the app's areas, and no machine's pages while none is open", async ({
  page,
}) => {
  await expect(sidebar(page).getByRole("link")).toHaveText([
    "Machines",
    "Factory floor",
    "Agents",
  ]);
  await expect(page.getByTestId("sidebar-machine")).toHaveCount(0);
});

test("opens the demo from the list, with its pages under its name", async ({
  page,
}) => {
  await machines(page)
    .getByRole("button", { name: /^Demo signals/ })
    .click();

  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
  await expect(page).toHaveURL(/#\/timeline$/);
  await expect(page.getByTestId("sidebar-machine")).toHaveText("Demo signals");
  await expect(place(page, "Timeline")).toHaveAttribute("aria-current", "page");
  await page.screenshot({ path: "test-results/demo-timeline.png" });
});

test("leaves nothing open on going home with no machine connected", async ({
  page,
}) => {
  await machines(page)
    .getByRole("button", { name: /^Demo signals/ })
    .click();
  await expect(place(page, "Timeline")).toBeVisible();

  await place(page, "Machines").click();

  await expect(title(page, "Machines")).toBeVisible();
  await expect(page.getByTestId("sidebar-machine")).toHaveCount(0);
});

test("goes to an area from the sidebar", async ({ page }) => {
  await place(page, "Agents").click();

  await expect(title(page, "Agents")).toBeVisible();
  await expect(place(page, "Agents")).toHaveAttribute("aria-current", "page");
  await expect(page.getByLabel("Machine address")).toHaveCount(0);
});

test("shows every robot on the factory floor, the one that is down first with its warning", async ({
  page,
}) => {
  await place(page, "Factory floor").click();

  await expect(title(page, "Factory floor")).toBeVisible();
  await expect(place(page, "Factory floor")).toHaveAttribute(
    "aria-current",
    "page",
  );
  // With nothing known, only the made-up robot that is down; never the demo.
  const panels = page
    .getByRole("list", { name: "Robots" })
    .getByTestId("floor-panel");
  await expect(panels).toHaveCount(1);
  await expect(panels.first()).toHaveAttribute("data-state", "down");
  await expect(panels.first()).toContainText("welder-2");
  await expect(panels.first().getByRole("alert")).toHaveText(
    "welder-2 is down",
  );
  await expect(page.getByTestId("floor-summary")).toHaveText(
    "1 robot · 1 warning",
  );
  await page.screenshot({ path: "test-results/factory-floor.png" });
});

test("comes back to the same place after a reload", async ({ page }) => {
  await place(page, "Agents").click();
  await expect(title(page, "Agents")).toBeVisible();

  await page.reload();

  await expect(title(page, "Agents")).toBeVisible();
});

test("goes back with the browser's back button", async ({ page }) => {
  await machines(page)
    .getByRole("button", { name: /^Demo signals/ })
    .click();
  await expect(place(page, "Timeline")).toBeVisible();

  await page.goBack();

  await expect(title(page, "Machines")).toBeVisible();
});

test("goes to a place clicked while it is still starting", async ({ page }) => {
  // The script that draws the app's pages is held back, so the page is still starting,
  // as on a busy computer, when the place is clicked.
  let release = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route("**/_next/static/chunks/**/*.js", async (route) => {
    const response = await route.fetch();
    const body = await response.text();
    if (body.includes("disrupt.signal-list.v1")) await held;
    await route.fulfill({ response, body });
  });
  await page.reload({ waitUntil: "domcontentloaded" });
  // React has begun to start the app, so Next has read the address.
  await page.waitForFunction(() =>
    Object.keys(document).some((key) => key.startsWith("__reactContainer$")),
  );

  await place(page, "Agents").click();
  release();

  await expect(title(page, "Agents")).toBeVisible();
  await expect(page).toHaveURL(/#\/agents$/);
});

test("goes home from a place it does not know", async ({ page }) => {
  await page.goto("/#/nowhere");

  await expect(title(page, "Machines")).toBeVisible();
});

test("keeps the command palette in the same corner on every page", async ({
  page,
}) => {
  const palette = page.getByRole("button", { name: /^Search or run/ });
  const corner = async () => {
    const box = await palette.boundingBox();
    return box && { x: Math.round(box.x), y: Math.round(box.y) };
  };
  await expect(palette).toBeVisible();
  const atHome = await corner();

  await place(page, "Agents").click();
  await expect(title(page, "Agents")).toBeVisible();
  expect(await corner()).toEqual(atHome);

  await page.goto("/#/timeline");
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
  expect(await corner()).toEqual(atHome);
});
