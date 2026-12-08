import { expect, type Locator, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { CONNECTING, frameCount } from "./helpers";

/**
 * What viam-server's own vision services find, drawn over the camera's picture, on a
 * real viam-server (`e2e/fixtures/vision-machine.json`) through an engine these tests
 * have to themselves, which records into a fresh folder.
 *
 * The camera `shapes` serves a fixed picture of a red square and a blue bar
 * (`fixtures/vision-shapes.png`, 640 × 480), and two colour detectors look at it.
 * The fake service, which looks at a camera called `fake_camera`, finds the same thing
 * in every picture and gives it a label. `plain` has no service.
 */
const MACHINE = "localhost:18096";
const ENGINE = { url: "ws://127.0.0.1:4788", token: "vision" };

/** The red square, as fractions of the picture: 80 to 239 across, 120 to 279 down. */
const RED = {
  left: 80 / 640,
  top: 120 / 480,
  right: 239 / 640,
  bottom: 279 / 480,
};

test.describe.configure({ mode: "serial" });

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

test.beforeEach(async ({ page }) => {
  await engine(async (link) => {
    await link.endRecording();
    await link.disconnectMachine();
  });
  await page.goto("/?port=4788&token=vision&viam=1#/timeline");
  await page.evaluate(() => localStorage.clear());
  await page.reload();
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
});

test.afterAll(async () => {
  await engine(async (link) => {
    await link.endRecording();
    await link.disconnectMachine();
  });
});

const machineButton = (page: Page) => page.getByTestId("machine");
const recordingsButton = (page: Page) => page.getByTestId("recordings");
const boxes = (scope: Page | Locator) => scope.getByTestId("vision-box");
const box = (scope: Page | Locator, name: string) =>
  scope.getByRole("img", { name, exact: true });
const services = (scope: Page | Locator) =>
  scope.getByRole("group", { name: "Vision service" });

async function connect(page: Page) {
  await machineButton(page).click();
  await page.getByLabel("Machine address").fill(MACHINE);
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
}

/** Connects and opens the controls for `camera`, from the machine's popover. */
async function control(page: Page, camera: string) {
  await connect(page);
  await page.getByRole("button", { name: `Control ${camera}` }).click();
  await expect(page.getByTestId("controls")).toHaveAttribute(
    "data-component",
    camera,
  );
}

/** Picks one of a row of pills by what it reads. */
async function pick(group: Locator, option: string) {
  await group.getByText(option, { exact: true }).click();
  await expect(group.getByRole("radio", { name: option })).toBeChecked();
}

/**
 * Where `outline` sits over `picture`, as fractions of the picture's width and
 * height, measured on screen.
 *
 * The layer draws each picture's results afresh, about 15 times a second, so the
 * outline found can be gone by the time it is measured. Only that is tried again:
 * an outline that is measured is returned however it sits, for the caller to judge.
 */
async function placed(outline: Locator, picture: Locator) {
  for (let tries = 0; tries < 20; tries++) {
    const [o, p] = await Promise.all([
      outline.boundingBox(),
      picture.boundingBox(),
    ]);
    if (o && p) {
      return {
        left: (o.x - p.x) / p.width,
        top: (o.y - p.y) / p.height,
        right: (o.x + o.width - p.x) / p.width,
        bottom: (o.y + o.height - p.y) / p.height,
      };
    }
  }
  throw new Error("not on screen");
}

/** Expects `outline` to sit over the red square of `picture`, within a pixel or two. */
async function overTheRedSquare(outline: Locator, picture: Locator) {
  const width = (await picture.boundingBox())?.width ?? 1;
  const slack = 2 / width;
  const at = await placed(outline, picture);
  for (const edge of ["left", "top", "right", "bottom"] as const) {
    expect(Math.abs(at[edge] - RED[edge]), edge).toBeLessThan(slack);
  }
}

test.describe("on Control", () => {
  test("draws a box with its label and confidence around what a colour detector found", async ({
    page,
  }) => {
    await control(page, "shapes");
    const picture = page.getByTestId("camera-picture");
    // The camera's own picture is a canvas the size of the camera's: the layer must
    // lie over it, whatever its shape on screen.
    const layer = page.getByTestId("vision-layer");

    // The camera's services by name, the first shown. viam-server may build a
    // detector on its next try, five seconds on, and the camera asks for its
    // services again as often.
    await expect(services(page).getByRole("radio")).toHaveCount(3, {
      timeout: 20_000,
    });
    await expect(
      services(page).getByRole("radio", { name: "blue-finder" }),
    ).toBeChecked();
    await expect(box(layer, "blue bar 1.00")).toBeVisible();

    await pick(services(page), "red-finder");

    const red = box(layer, "red square 1.00");
    await expect(red).toBeVisible();
    await expect(red).toContainText("red square");
    await expect(red).toContainText("1.00");
    await expect(boxes(layer)).toHaveCount(1);
    await overTheRedSquare(red, picture);
    await page.screenshot({ path: "test-results/vision-control.png" });

    await pick(services(page), "Off");

    await expect(boxes(layer)).toHaveCount(0);
    // Pictures keep coming, without a service.
    const drawn = Number(await picture.getAttribute("data-pictures"));
    await expect
      .poll(async () => Number(await picture.getAttribute("data-pictures")))
      .toBeGreaterThan(drawn + 2);
    await expect(boxes(layer)).toHaveCount(0);
  });

  test("stops asking for pictures once Control is closed", async ({ page }) => {
    await control(page, "shapes");
    const picture = page.getByTestId("camera-picture");
    await expect
      .poll(async () => Number(await picture.getAttribute("data-pictures")))
      .toBeGreaterThan(2);

    // The panel stays mounted, hidden, with the camera chosen.
    await page
      .getByRole("navigation", { name: "Places" })
      .getByRole("link", { name: "Timeline", exact: true })
      .click();
    await expect(picture).toBeHidden();
    await page.waitForTimeout(500);
    const drawn = Number(await picture.getAttribute("data-pictures"));
    await page.waitForTimeout(1500);

    expect(Number(await picture.getAttribute("data-pictures"))).toBe(drawn);
  });

  test("labels the whole picture with the labels a service gives it", async ({
    page,
  }) => {
    await control(page, "fake_camera");
    const layer = page.getByTestId("vision-layer");

    const labels = layer.getByTestId("vision-labels");
    await expect(labels).toContainText("a_classification", { timeout: 20_000 });
    await expect(labels).toContainText("0.85");
    await expect(box(layer, "a_detection 0.92")).toBeVisible();
    await page.screenshot({ path: "test-results/vision-classifier.png" });
  });

  test("shows nothing new on a camera no vision service is for", async ({
    page,
  }) => {
    await control(page, "plain");
    const picture = page.getByTestId("camera-picture");
    await expect
      .poll(async () => Number(await picture.getAttribute("data-pictures")))
      .toBeGreaterThan(2);

    await expect(services(page)).toHaveCount(0);
    await expect(boxes(page)).toHaveCount(0);
  });
});

test.describe("beside the plots", () => {
  const cameraButton = (page: Page) =>
    page.getByRole("button", { name: "Camera", exact: true });
  const strip = (page: Page) => page.getByTestId("camera-panel");
  const picture = (page: Page) => page.getByTestId("camera-panel-picture");

  /** Points at a fraction of the way across the first plot. */
  async function pointAt(page: Page, across: number) {
    const plot = page.getByTestId("plot-body").first();
    const area = await plot.boundingBox();
    if (!area) throw new Error("the plot is not on screen");
    await page.mouse.move(
      area.x + area.width * across,
      area.y + area.height / 2,
    );
  }

  /** Shows `camera` under the plots, and no other. */
  async function showCamera(page: Page, camera: string) {
    await cameraButton(page).click();
    await expect(strip(page)).toBeVisible();
    const toggles = strip(page).getByRole("group", { name: "Cameras" });
    if (!(await toggles.getByRole("checkbox", { name: camera }).isChecked())) {
      await toggles.getByText(camera, { exact: true }).click();
    }
    for (const other of await toggles.getByRole("checkbox").all()) {
      const name = await other.getAttribute("value");
      if (name !== camera && (await other.isChecked())) {
        await toggles.getByText(name ?? "", { exact: true }).click();
      }
    }
    await expect(page.getByTestId("camera-tile")).toHaveCount(1);
    await expect(toggles.getByRole("checkbox", { name: camera })).toBeChecked();
  }

  test("draws the boxes live, and plays each picture back with what was found in it", async ({
    page,
  }) => {
    await connect(page);
    await page.keyboard.press("Escape");
    await showCamera(page, "shapes");
    await expect(services(strip(page)).getByRole("radio")).toHaveCount(3, {
      timeout: 20_000,
    });
    await pick(services(strip(page)), "red-finder");

    const red = box(strip(page), "red square 1.00");
    await expect(red).toBeVisible();
    await expect(picture(page)).toHaveAttribute("data-moment", "live");
    await overTheRedSquare(red, picture(page));
    await page.screenshot({ path: "test-results/vision-live.png" });

    // Recorded by hand: first with the detector, then with it turned off.
    const header = page.locator("header");
    await header.getByRole("button", { name: "Record", exact: true }).click();
    await expect(recordingsButton(page)).toHaveAttribute(
      "data-recording",
      "named",
    );
    await page.waitForTimeout(2000);
    await pick(services(strip(page)), "Off");
    await expect(boxes(strip(page))).toHaveCount(0);
    await page.waitForTimeout(2000);
    await header.getByRole("button", { name: "End recording" }).click();
    await expect(recordingsButton(page)).toHaveAttribute(
      "data-recording",
      "auto",
    );
    await recordingsButton(page).click();
    await page
      .getByTestId("recording")
      .filter({ hasNotText: "Recording now" })
      .filter({ hasText: /^Recording/ })
      .first()
      .getByRole("button", { name: /^Play back/ })
      .click();
    await expect(page.getByTestId("playback")).toContainText("Playing back");
    // Every camera is taken whether shown or not, so the recording holds them all.
    await showCamera(page, "shapes");
    await expect(
      strip(page).getByRole("group", { name: "Cameras" }).getByRole("checkbox"),
    ).toHaveCount(3);
    // A recording offers no services to choose: it shows what was recorded.
    await expect(services(strip(page))).toHaveCount(0);

    // Swept from its end back to before it began, each picture is shown with what was
    // found in it: none after the detector was turned off, the square before.
    const seen: { atNs: string; takenNs: bigint; boxed: boolean }[] = [];
    let moment = await picture(page).getAttribute("data-moment");
    for (let across = 0.98; across > 0.02; across -= 0.02) {
      await pointAt(page, across);
      // Until the picture of the new moment is drawn, or there is none that early.
      await expect
        .poll(async () => {
          const [now, missing] = await Promise.all([
            picture(page).getAttribute("data-moment"),
            picture(page).getAttribute("data-missing"),
          ]);
          return now !== moment || missing !== null;
        })
        .toBe(true);
      if ((await picture(page).getAttribute("data-missing")) !== null) break;
      moment = await picture(page).getAttribute("data-moment");
      const taken = await picture(page).getAttribute("data-t-ns");
      if (taken === null) continue;
      seen.push({
        atNs: moment?.slice(3) ?? "",
        takenNs: BigInt(taken),
        boxed: (await boxes(strip(page)).count()) > 0,
      });
    }
    const said = seen
      .map(
        (s) => `at ${s.atNs} taken ${s.takenNs} ${s.boxed ? "boxed" : "plain"}`,
      )
      .join("\n");
    const boxed = seen.filter((s) => s.boxed).map((s) => s.takenNs);
    const plain = seen.filter((s) => !s.boxed).map((s) => s.takenNs);
    expect(boxed.length, said).toBeGreaterThan(0);
    expect(plain.length, said).toBeGreaterThan(0);
    // Every picture taken through the detector came before every one taken without.
    const lastBoxed = boxed.reduce((a, b) => (a > b ? a : b));
    const firstPlain = plain.reduce((a, b) => (a < b ? a : b));
    expect(lastBoxed < firstPlain, said).toBe(true);
    await page.screenshot({ path: "test-results/vision-playback.png" });
  });
});
