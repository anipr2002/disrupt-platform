import { expect, type Page, test } from "@playwright/test";

/**
 * The app's update, as the desktop window shows it. The updater lives only inside
 * Tauri, so each page is given a stand-in for Tauri's bridge before it loads: it hands
 * the window the demo engine's address, as the desktop shell does, and answers the
 * updater and process plugins' calls with a release 0.2.0, recording each call. The
 * app's own code, Tauri's plugin bindings included, runs unchanged against it.
 *
 * What holds the restart while something can move is in `updates.test.ts`; a signed
 * bundle installing itself can only be tried with a real release.
 */

/** Runs in the page before the app: Tauri's bridge, as far as these tests need it. */
function fakeTauri({ url, token }: { url: string; token: string }) {
  const calls: string[] = [];
  let next = 1;
  const w = window as unknown as Record<string, unknown>;
  w.__updateCalls = calls;
  // What Tauri's event API calls when a listener is let go, as the file drop's is.
  w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  w.__TAURI_INTERNALS__ = {
    metadata: {
      currentWindow: { label: "main" },
      currentWebview: { windowLabel: "main", label: "main" },
    },
    transformCallback(callback: (value: unknown) => void) {
      const id = next++;
      w[`_${id}`] = callback;
      return id;
    },
    unregisterCallback(id: number) {
      delete w[`_${id}`];
    },
    convertFileSrc: (path: string) => path,
    async invoke(command: string) {
      calls.push(command);
      switch (command) {
        case "data_endpoint":
          return { url, token };
        case "plugin:updater|check":
          return {
            rid: 41,
            currentVersion: "0.1.0",
            version: "0.2.0",
            date: null,
            body: null,
            rawJson: {},
          };
        case "plugin:updater|download":
          return 42;
        default:
          return null;
      }
    },
  };
}

const calls = (page: Page) =>
  page.evaluate(
    () => (window as unknown as { __updateCalls: string[] }).__updateCalls,
  );

/** The updater's and the process plugin's calls, in order. */
const updateCalls = async (page: Page) =>
  (await calls(page)).filter((c) => /^plugin:(updater|process)\|/.test(c));

const update = (page: Page) => page.getByTestId("update");

test.beforeEach(async ({ page }) => {
  await page.clock.install();
  await page.addInitScript(fakeTauri, {
    url: "ws://127.0.0.1:4780",
    token: "dev",
  });
  await page.goto("/");
  // Next's badge, drawn only by the dev server, sits over the sidebar's foot.
  await page.addStyleTag({ content: "nextjs-portal { display: none; }" });
  // The app sets its timer once it has started: the clock moves only after that.
  await expect(page.getByRole("navigation", { name: "Places" })).toBeVisible();
  await expect
    .poll(async () => (await calls(page)).includes("data_endpoint"))
    .toBe(true);
});

test("says nothing until a release has been looked for", async ({ page }) => {
  await page.clock.fastForward(20_000);

  await expect(update(page)).toHaveCount(0);
  expect(await updateCalls(page)).toEqual([]);
});

test("shows a release once downloaded, and restarts into it when asked", async ({
  page,
}) => {
  await page.clock.fastForward(31_000);

  await expect(update(page)).toContainText("Version 0.2.0 is ready");
  expect(await updateCalls(page)).toEqual([
    "plugin:updater|check",
    "plugin:updater|download",
  ]);
  await page.screenshot({ path: "test-results/update-ready.png" });

  await update(page).getByRole("button", { name: "Restart to update" }).click();

  await expect
    .poll(() => updateCalls(page))
    .toEqual([
      "plugin:updater|check",
      "plugin:updater|download",
      "plugin:updater|install",
      "plugin:process|restart",
    ]);
});

test("restarts into the release from the command palette", async ({ page }) => {
  await page.clock.fastForward(31_000);
  await expect(update(page)).toBeVisible();

  await page.keyboard.press("Meta+k");
  await page.keyboard.type("update");
  await expect(page.getByRole("option", { selected: true })).toContainText(
    "Restart to update to 0.2.0",
  );
  await page.keyboard.press("Enter");

  await expect
    .poll(async () => (await updateCalls(page)).slice(-2))
    .toEqual(["plugin:updater|install", "plugin:process|restart"]);
});

test("keeps only an icon in the narrow sidebar, named by its title", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1100, height: 800 });
  await page.clock.fastForward(31_000);

  const icon = update(page).getByRole("button", {
    name: "Version 0.2.0 is ready. Restart to update",
  });
  await expect(icon).toBeVisible();
  await page.screenshot({ path: "test-results/update-ready-narrow.png" });
});
