// Checks the built app for things that would slow its main screen down without
// anyone noticing. Run after `next build`: `pnpm --filter @disrupt/desktop check:bundle`.
//
// It checks two things. The main screen ships only the icons it uses: the set has 180,
// one module each (`src/components/icons/bulk/`), and if the bundler stops dropping
// the unused ones, or puts the icons of every page in one script again, they land in
// the main screen's scripts. And three.js, which only the Scene page draws with, is
// fetched when that page is first shown, not with the main screen.

import { readFileSync } from "node:fs";

const OUT = new URL("../out/", import.meta.url);
const ICON_NAMES = new Set(
  readFileSync(
    new URL("../src/components/icons/bulk.generated.ts", import.meta.url),
    "utf8",
  )
    .matchAll(/from "\.\/bulk\/([a-z0-9-]+)"/g)
    .map((match) => match[1]),
);
/** More than any screen needs; far fewer than the whole set. */
const MOST_ICONS_ON_ONE_SCREEN = 40;

const html = readFileSync(new URL("index.html", OUT), "utf8");
const scripts = [
  ...new Set(html.match(/_next\/static\/chunks\/[^"]+\.js/g) ?? []),
];
const shipped = new Set();
/** A message only three.js's renderer carries, which survives minifying. */
const THREE_JS = "WebGLRenderer: Error creating WebGL context";
const withThree = [];
for (const script of scripts) {
  const code = readFileSync(new URL(script, OUT), "utf8");
  if (code.includes(THREE_JS)) withThree.push(script);
  // Each icon reaches the bundle as its name followed by its shapes.
  for (const [, name] of code.matchAll(
    /"([a-z0-9-]+)",\s*\[\s*\{\s*"?kind"?:/g,
  )) {
    if (ICON_NAMES.has(name)) shipped.add(name);
  }
}

console.log(
  `The main screen ships ${shipped.size} of ${ICON_NAMES.size} icons.`,
);
if (shipped.size > MOST_ICONS_ON_ONE_SCREEN) {
  console.error(
    "More than one screen shows: icons it does not show are in its scripts " +
      `(${[...shipped].sort().join(", ")}). Check that each icon in ` +
      "src/components/icons/bulk/ is marked /*#__PURE__*/ and is a module of its " +
      "own, and that bulk.generated.ts only names them.",
  );
  process.exit(1);
}
if (shipped.size === 0) {
  console.error(
    "No icons were found at all, so this check can no longer see them.",
  );
  process.exit(1);
}

if (withThree.length > 0) {
  console.error(
    `three.js is in the main screen's scripts (${withThree.join(", ")}). ` +
      "Load the scene with next/dynamic, as scene-page.tsx does.",
  );
  process.exit(1);
}
console.log("three.js is not in the main screen's scripts.");
