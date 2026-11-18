// Spike: how long does a binary PCD cloud take to decode in JavaScript, in Node and in
// WebKit (the engine Tauri uses on macOS)? Decodes into positions (three floats a
// point) and colours (three bytes a point), as the Rust spike does.
//
// Usage, from apps/desktop so Playwright resolves:
//   node ../../spikes/point-clouds/decode.mjs <file.pcd>...

import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(`${process.cwd()}/package.json`);
const { webkit } = require("@playwright/test");

function decode(buffer) {
  const bytes = new Uint8Array(buffer);
  let at = 0;
  const lines = [];
  for (;;) {
    const end = bytes.indexOf(10, at);
    const line = new TextDecoder().decode(bytes.subarray(at, end)).trim();
    at = end + 1;
    lines.push(line);
    if (line.startsWith("DATA")) break;
  }
  const field = (name) =>
    lines.find((l) => l.startsWith(name))?.slice(name.length).trim() ?? "";
  const fields = field("FIELDS").split(/\s+/);
  const points = Number(field("POINTS"));
  const stride = fields.length * 4;
  const view = new DataView(buffer, at);
  const positions = new Float32Array(points * 3);
  const colours = fields[3] === "rgb" ? new Uint8Array(points * 3) : null;
  for (let i = 0; i < points; i++) {
    const o = i * stride;
    positions[i * 3] = view.getFloat32(o, true);
    positions[i * 3 + 1] = view.getFloat32(o + 4, true);
    positions[i * 3 + 2] = view.getFloat32(o + 8, true);
    if (colours) {
      const c = view.getUint32(o + 12, true);
      colours[i * 3] = (c >> 16) & 255;
      colours[i * 3 + 1] = (c >> 8) & 255;
      colours[i * 3 + 2] = c & 255;
    }
  }
  return { positions, colours };
}

function time(buffer, runs) {
  const times = [];
  for (let i = 0; i < runs; i++) {
    const t = performance.now();
    const cloud = decode(buffer);
    times.push(performance.now() - t);
    if (cloud.positions.length === 0) throw new Error("empty");
  }
  times.sort((a, b) => a - b);
  return { p50: times[Math.floor(runs / 2)], min: times[0] };
}

const browser = await webkit.launch();
const page = await browser.newPage();
await page.setContent("<html><body></body></html>");
await page.addScriptTag({
  content: `${decode.toString()}\n${time.toString()}\nwindow.time = time;`,
});

for (const file of process.argv.slice(2)) {
  const data = readFileSync(file);
  const buffer = data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength);
  const node = time(buffer, 30);
  const inWebkit = await page.evaluate(async (b64) => {
    const raw = atob(b64);
    const bytes = new Uint8Array(raw.length);
    for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
    return window.time(bytes.buffer, 30);
  }, data.toString("base64"));
  console.log(JSON.stringify({ file, bytes: data.length, node, webkit: inWebkit }));
}
await browser.close();
