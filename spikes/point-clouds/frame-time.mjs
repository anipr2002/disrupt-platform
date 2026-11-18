// Spike: how long does a frame of the Scene's point cloud layer take in WebKit, with a
// full budget of points? Draws N points the way `components/scene/layers/point-clouds.ts`
// does (one THREE.Points, Float32 positions, Uint16 normalised colours, PointsMaterial of
// 2 pixels, no attenuation, pixel ratio 2) on a 1200 × 800 canvas, and times:
//   still:  render, then a one-pixel readPixels, which waits for the GPU to finish;
//   new:    the same with a new cloud put in the buffers first, as each arrives.
// Timing draw calls alone measures nothing: WebGL returns before the GPU has worked
// (docs/learnings.md, 2026-11-13).
//
// Usage, from apps/desktop so Playwright and three resolve:
//   node ../../spikes/point-clouds/frame-time.mjs

import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(`${process.cwd()}/package.json`);
const { webkit } = require("@playwright/test");
const build = `${process.cwd()}/node_modules/three/build`;

const page_ = `<!doctype html><html><body style="margin:0">
<canvas id="c" style="width:1200px;height:800px"></canvas>
<script type="importmap">{"imports":{"three":"/three.module.js"}}</script>
<script type="module">
import * as THREE from "three";
window.measure = async (count, frames) => {
  const canvas = document.getElementById("c");
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: true });
  renderer.setPixelRatio(2);
  renderer.setSize(1200, 800, false);
  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0xffffff);
  const camera = new THREE.PerspectiveCamera(45, 1.5, 1, 100000);
  camera.position.set(600, -2200, 1400);
  camera.lookAt(600, 400, 0);
  const positions = new THREE.BufferAttribute(new Float32Array(count * 3), 3);
  const colours = new THREE.BufferAttribute(new Uint16Array(count * 3), 3, true);
  positions.setUsage(THREE.DynamicDrawUsage);
  colours.setUsage(THREE.DynamicDrawUsage);
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", positions);
  geometry.setAttribute("color", colours);
  const points = new THREE.Points(geometry, new THREE.PointsMaterial({ size: 2, sizeAttenuation: false, vertexColors: true }));
  points.frustumCulled = false;
  points.scale.setScalar(1000);
  scene.add(points);
  const side = Math.ceil(Math.sqrt(count));
  const fill = (shift) => {
    const p = positions.array, c = colours.array;
    for (let i = 0; i < count; i++) {
      const x = (i % side) / side, y = Math.floor(i / side) / side;
      p[i * 3] = x * 1.28; p[i * 3 + 1] = y * 0.72; p[i * 3 + 2] = 0.25 * Math.hypot(x, y) + shift;
      c[i * 3] = 65535 * (1 - x); c[i * 3 + 1] = 65535 * (1 - y); c[i * 3 + 2] = 65535 * x;
    }
    for (const a of [positions, colours]) { a.clearUpdateRanges(); a.addUpdateRange(0, count * 3); a.needsUpdate = true; }
  };
  const gl = renderer.getContext();
  const pixel = new Uint8Array(4);
  const frame = () => { renderer.render(scene, camera); gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel); };
  fill(0);
  frame(); frame();
  const still = [], fresh = [];
  for (let i = 0; i < frames; i++) {
    const t = performance.now(); frame(); still.push(performance.now() - t);
  }
  // A new cloud each frame; filling the arrays stands for the copy from the message,
  // which is a set() of a view, so only the upload and draw are timed.
  for (let i = 0; i < frames; i++) {
    fill(i * 0.001);
    const t = performance.now(); frame(); fresh.push(performance.now() - t);
  }
  renderer.dispose();
  const stats = (a) => { a.sort((x, y) => x - y); return { p50: a[Math.floor(a.length / 2)], p95: a[Math.floor(a.length * 0.95)], max: a[a.length - 1] }; };
  return { count, still: stats(still), new: stats(fresh) };
};
window.ready = true;
</script></body></html>`;

const browser = await webkit.launch();
const page = await browser.newPage({ viewport: { width: 1200, height: 800 } });
await page.route("http://bench.local/**", (route) => {
  const path = new URL(route.request().url()).pathname;
  if (path === "/") return route.fulfill({ contentType: "text/html", body: page_ });
  return route.fulfill({
    contentType: "text/javascript",
    body: readFileSync(`${build}${path}`),
  });
});
await page.goto("http://bench.local/");
await page.waitForFunction(() => window.ready === true);
for (const count of [250_000, 500_000, 1_000_000]) {
  const result = await page.evaluate(([n]) => window.measure(n, 60), [count]);
  console.log(JSON.stringify(result));
}
await browser.close();
