import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { freePort, PAGE, recording } from "./live-helpers";

/**
 * Recordings kept by a data platform server, listed and opened from the home screen: a
 * `disrupt-platform` server the spec builds and starts itself, on a free port of this
 * computer's loopback with a folder of its own, and recordings uploaded to it with the
 * program's own `upload` (copies of `e2e/fixtures/make_recording.py`'s, under names of
 * each test's own, so each opens on a dashboard of its own).
 */

const ROOT = path.resolve(__dirname, "../../..");
const PROGRAM = path.join(ROOT, "target", "debug", "disrupt-platform");

let server: ChildProcess | null = null;
let serverUrl = "";
let data = "";

test.beforeAll(async () => {
  test.setTimeout(600_000);
  execFileSync(
    "cargo",
    ["build", "-p", "disrupt-platform-server", "--bin", "disrupt-platform"],
    { cwd: ROOT, stdio: "inherit" },
  );
  data = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-platform-"));
  const child = spawn(
    PROGRAM,
    ["serve", "--listen", "127.0.0.1:0", "--data", data],
    { stdio: ["ignore", "pipe", "inherit"] },
  );
  server = child;
  serverUrl = await new Promise<string>((resolve, reject) => {
    let said = "";
    child.stdout?.on("data", (chunk: Buffer) => {
      said += chunk.toString();
      const found = /listening on (http:\/\/\S+)/.exec(said);
      if (found?.[1]) resolve(found[1]);
    });
    child.once("exit", (code) =>
      reject(new Error(`the platform server ended (${code}): ${said}`)),
    );
  });
});

test.afterAll(() => {
  server?.kill();
  server = null;
  if (data) rmSync(data, { recursive: true, force: true });
});

/** Uploads a copy of the recording called `name` as `device`'s; answers its ID. */
function upload(name: string, device: string): string {
  const said = execFileSync(
    PROGRAM,
    ["upload", recording(name), "--server", serverUrl, "--device", device],
    { encoding: "utf8" },
  );
  return said.split("\t")[0] ?? "";
}

/** The home screen's recording form, offering a server's recordings at `url`. */
async function listServer(page: Page, url: string) {
  await page.goto(PAGE);
  await page.getByTestId("source-kind-files").click();
  await page.getByTestId("recording-from-server").click();
  await page.getByTestId("server-address").fill(url);
  await page.getByTestId("server-list").click();
}

const row = (page: Page, id: string) =>
  page.locator(`[data-testid="server-row"][data-id="${id}"]`);

test("a server's recordings are listed by device, and one opens read from the server", async ({
  page,
}) => {
  const first = upload("platform-rover-1", "rover-1");
  const second = upload("platform-rover-2", "rover-2");

  await listServer(page, serverUrl);

  await expect(row(page, first)).toBeVisible();
  await expect(row(page, second)).toBeVisible();
  await expect(row(page, second)).toContainText("platform-rover-2.mcap");
  await expect(row(page, second)).toContainText(/rover-2 · 20 s · [\d.]+ kB/);
  await expect(page.getByText("There is no sign-in yet")).toBeVisible();

  await page.screenshot({ path: "test-results/live-platform-list.png" });

  await page.getByTestId("server-device").click();
  await page.getByRole("option", { name: "rover-2" }).click();
  await expect(row(page, first)).toHaveCount(0);
  await expect(page.getByTestId("server-row")).toHaveCount(1);
  await expect(page.getByRole("listbox")).toHaveCount(0);
  await page.screenshot({ path: "test-results/live-platform-device.png" });

  await row(page, second).click();

  await expect(page.getByTestId("live")).toHaveAttribute(
    "data-state",
    "connected",
    { timeout: 15_000 },
  );
  await expect(page.getByTestId("playback-bar")).toBeVisible();
  // The recording's own topics, read from the server: what the same file offers.
  await expect(page.getByTestId("dashboard-suggestion")).toHaveCount(4);
  await page.screenshot({ path: "test-results/live-platform-open.png" });
});

test("the server listed last is listed again when the home screen shows", async ({
  page,
}) => {
  const id = upload("platform-again", "rover-1");
  await listServer(page, serverUrl);
  await expect(row(page, id)).toBeVisible();

  await page.reload();
  await page.getByTestId("source-kind-files").click();

  await expect(page.getByTestId("server-address")).toHaveValue(serverUrl);
  await expect(row(page, id)).toBeVisible();
});

test("a server that is not there is said to be unreachable", async ({
  page,
}) => {
  const nowhere = `http://127.0.0.1:${await freePort()}`;

  await listServer(page, nowhere);

  await expect(page.getByTestId("server-problem")).toContainText(
    `nothing answers at ${nowhere}`,
  );
  await expect(page.getByTestId("server-recordings")).toHaveCount(0);
});

/** Opens the timeline and waits for its tracks' first counts, in milliseconds since `from`. */
async function tracksAfter(page: Page, from: number): Promise<number> {
  const toggle = page.getByTestId("timeline-toggle");
  if ((await toggle.getAttribute("aria-expanded")) !== "true")
    await toggle.click();
  await expect(page.getByTestId("timeline-canvas")).toHaveAttribute(
    "data-answers",
    /^[1-9]/,
    { timeout: 15_000 },
  );
  return Date.now() - from;
}

test("a recording opens from the server about as quickly as from disk", async ({
  page,
}) => {
  const id = upload("platform-timing-server", "rover-1");
  const fromFile = async (name: string) => {
    await page.goto(PAGE);
    await page.getByTestId("source-kind-files").click();
    await page.getByTestId("recording-from-files").click();
    await page.getByTestId("source-paths").fill(recording(name));
    const from = Date.now();
    await page.getByTestId("bridge-connect").click();
    return tracksAfter(page, from);
  };
  // Once first, so neither measure pays for the page's first timeline.
  await fromFile("platform-timing-warm");
  const fromDisk = await fromFile("platform-timing-disk");

  await listServer(page, serverUrl);
  await expect(row(page, id)).toBeVisible();
  const from = Date.now();
  await row(page, id).click();
  const fromServer = await tracksAfter(page, from);

  test.info().annotations.push({
    type: "time to first tracks",
    description: `from disk ${fromDisk} ms, from the server ${fromServer} ms`,
  });
  console.log(
    `time to first tracks: from disk ${fromDisk} ms, from the server ${fromServer} ms`,
  );
  // Loopback adds a few requests; anything near a second more means a whole read.
  expect(fromServer).toBeLessThan(fromDisk + 1000);
});
