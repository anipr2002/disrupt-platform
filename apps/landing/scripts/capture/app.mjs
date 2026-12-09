/**
 * Driving the real desktop app for the landing page's pictures and videos: a browser on
 * this computer's GPU, the app's UI at the size its window opens at, and the steps a
 * person takes to open a source and lay out its dashboard. Nothing here draws anything:
 * every pixel the page shows comes from the app itself.
 *
 *   # the engine and the desktop UI, as AGENTS.md says
 *   pnpm --filter @disrupt/desktop engine
 *   pnpm --filter @disrupt/desktop dev:web
 *
 * `DISRUPT_UI` (default http://localhost:3000) and `DISRUPT_PORT`/`DISRUPT_TOKEN`
 * (4780, dev) say where they are.
 */

import { createRequire } from "node:module";

const require = createRequire(
  new URL("../../../desktop/package.json", import.meta.url),
);
const { chromium } = require("@playwright/test");

export const UI = process.env.DISRUPT_UI ?? "http://localhost:3000";
export const PORT = process.env.DISRUPT_PORT ?? "4780";
export const TOKEN = process.env.DISRUPT_TOKEN ?? "dev";
/** The size the desktop window opens at, in CSS pixels. */
export const VIEW = { width: 1440, height: 900 };
export const out = new URL("../../public/app/", import.meta.url).pathname;

/**
 * Chromium drawing WebGL on the GPU through EGL: with its software renderer the 3D
 * panel holds the whole page to about 14 frames a second, on the GPU it is over 50.
 */
export async function launch({ scale = 2, view = VIEW } = {}) {
  const browser = await chromium.launch({
    args: [
      "--use-angle=gl-egl",
      "--ignore-gpu-blocklist",
      "--enable-gpu-rasterization",
    ],
  });
  const context = await browser.newContext({
    viewport: view,
    deviceScaleFactor: scale,
  });
  // Next's own badge in development is no part of the app.
  await context.addInitScript(() => {
    const style = () => {
      const s = document.createElement("style");
      s.textContent = "nextjs-portal{display:none!important}";
      document.head.append(s);
    };
    if (document.head) style();
    else document.addEventListener("DOMContentLoaded", style);
  });
  const page = await context.newPage();
  return { browser, context, page };
}

export const testid = (page, id) => page.locator(`[data-testid="${id}"]`);

/** The app, at a page of it (`#/live`, `#/agents`, …). */
export async function goto(page, hash = "") {
  await page.goto(`${UI}/?port=${PORT}&token=${TOKEN}${hash}`);
}

/** Open a recording from its paths, as the home screen's form opens one. */
export async function openFiles(page, paths) {
  await goto(page);
  await testid(page, "source-kind-files").click();
  await testid(page, "source-paths").fill(paths.join("\n"));
  await testid(page, "bridge-connect").click();
  await page
    .locator('[data-testid="live"][data-state="connected"]')
    .waitFor({ timeout: 60_000 });
  await testid(page, "playback-bar").waitFor();
  await testid(page, "recording-loader").waitFor({
    state: "detached",
    timeout: 60_000,
  });
}

/** Put the list of topics away and the timeline out, or in. */
export async function chrome(page, { timeline }) {
  const hide = page.getByRole("button", { name: "Hide topics" });
  if (await hide.count()) await hide.click();
  const toggle = testid(page, "timeline-toggle");
  const open = (await toggle.getAttribute("aria-expanded")) === "true";
  if (open !== timeline) await toggle.click();
}

let nextId = 1;
/** One request over a data link of our own, answered. */
export function ask(request) {
  return new Promise((resolve, reject) => {
    const socket = new WebSocket(`ws://127.0.0.1:${PORT}/?token=${TOKEN}`);
    const id = nextId++;
    socket.onopen = () => socket.send(JSON.stringify({ ...request, id }));
    socket.onmessage = (event) => {
      const reply = JSON.parse(String(event.data));
      if (reply.id !== id) return;
      socket.close();
      if (reply.type === "error")
        reject(new Error(reply.message ?? event.data));
      else resolve(reply);
    };
    socket.onerror = () => reject(new Error("data link unreachable"));
  });
}

/**
 * A dashboard laid out for a source before it is opened, kept by the engine as the
 * app keeps one a person arranged: the app opens with it shown.
 */
export async function arrange(machine, name, layout, more = {}) {
  await ask({
    type: "save_dashboard",
    machine,
    dashboard: {
      id: `landing-${name.toLowerCase().replace(/\W+/g, "-")}`,
      name,
      layout,
      ...more,
    },
    show: true,
  });
}

export const panel = (id, type, config = {}) => ({
  kind: "tabs",
  panels: [{ kind: "panel", id, type, config }],
  active: 0,
});
export const split = (direction, children, sizes) => ({
  kind: "split",
  direction,
  children,
  sizes: sizes ?? children.map(() => 1 / children.length),
});

/** How long the open recording is, in seconds, as its playback bar says. */
export async function length(page) {
  const text = await testid(page, "playback-bar").innerText();
  const shown = /\/\s*([\d:.]+)\s*s?/.exec(text)?.[1];
  if (!shown) throw new Error(`no length in "${text}"`);
  return seconds(shown);
}

/** Playback paused at about `seconds` into the recording: a click on its track. */
export async function seek(page, seconds) {
  const bar = testid(page, "playback-bar");
  const pause = bar.getByRole("button", { name: "Pause", exact: true });
  if (await pause.count()) await pause.click();
  const track = testid(page, "playback-track");
  const box = await track.boundingBox();
  const whole = await length(page);
  await page.mouse.click(
    box.x + (box.width * Math.min(seconds, whole)) / whole,
    box.y + box.height / 2,
  );
  await park(page);
}

const seconds = (shown) =>
  shown.split(":").reduce((sum, part) => sum * 60 + Number(part), 0);

/**
 * Played from the start to about `to` seconds at five times speed, then paused and set
 * back to one: what panels gather over time (a log's lines, a plot's history, runs of
 * states) is there, as a person playing it would see.
 */
export async function playTo(page, to) {
  await park(page);
  await page.keyboard.press("Home");
  for (let i = 0; i < 3; i++) await page.keyboard.press("Shift+ArrowUp");
  await page.keyboard.press("Space");
  const time = testid(page, "playback-time");
  for (;;) {
    if (seconds(await time.innerText()) >= to) break;
    await page.waitForTimeout(20);
  }
  await page.keyboard.press("Space");
  for (let i = 0; i < 3; i++) await page.keyboard.press("Shift+ArrowDown");
}

/** The pointer parked where it lights nothing up. */
export async function park(page) {
  await page.mouse.move(VIEW.width - 2, VIEW.height - 2);
  await page.evaluate(() => {
    if (document.activeElement instanceof HTMLElement)
      document.activeElement.blur();
  });
}
