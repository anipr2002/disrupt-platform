// Draws the page's Open Graph picture, public/og.png (1200 × 630): white, a pale
// blue wash from the top, and the mark beside the word, centred. Run with
// `node scripts/make-og.mjs`; needs rsvg-convert.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";

const gen = readFileSync("src/components/brand/wordmark.generated.ts", "utf8");
const str = (n) => gen.match(new RegExp(`${n} =\\s*"([^"]+)"`))[1];
const WORD = str("WORDMARK_PATH");
const [wx, wy, ww, wh] = str("WORDMARK_VIEW_BOX").split(" ").map(Number);
const WOUT = Number(gen.match(/WORDMARK_OUTLINE = (\d+)/)[1]);

const INDIGO = "#6366f1",
  FACE = "#ffffff",
  LIT = "#c7d2fe",
  CAP = "#4338ca",
  OUT = 22;
const struts = [
  [
    [
      "159.241",
      "111.537",
      "42",
      "170.874",
      "rotate(51.2899 159.241 111.537)",
      FACE,
    ],
    [
      "172.374",
      "127.924",
      "21",
      "170.874",
      "rotate(51.2899 172.374 127.924)",
      LIT,
    ],
    [
      null,
      null,
      "30.1668",
      "30.1668",
      "matrix(0.994569 0.104077 -0.115038 0.993361 159.073 111.672)",
      CAP,
    ],
    [
      null,
      null,
      "30.1668",
      "30.1668",
      "matrix(0.994569 0.104077 -0.115038 0.993361 25.7366 218.533)",
      CAP,
    ],
  ],
  [
    ["64", "28.8044", "42", "231.806", null, FACE],
    ["85", "28.8044", "21", "231.806", null, LIT],
    [
      null,
      null,
      "36.0087",
      "36.0087",
      "matrix(0.589114 -0.80805 0.589114 0.80805 64 29.0968)",
      CAP,
    ],
    [
      null,
      null,
      "36.0087",
      "36.0087",
      "matrix(0.589114 -0.80805 0.589114 0.80805 64 260.903)",
      CAP,
    ],
  ],
  [
    [
      "182.889",
      "152.464",
      "42",
      "185.721",
      "rotate(132.532 182.889 152.464)",
      FACE,
    ],
    [
      "168.693",
      "167.939",
      "21",
      "185.721",
      "rotate(132.532 168.693 167.939)",
      LIT,
    ],
    [
      null,
      null,
      "31.519",
      "31.519",
      "matrix(0.0900575 0.995937 -0.999992 -0.00402519 182.717 152.306)",
      CAP,
    ],
    [
      null,
      null,
      "31.519",
      "31.519",
      "matrix(0.0900575 0.995937 -0.999992 -0.00402519 45.8589 26.7589)",
      CAP,
    ],
  ],
];
const rect = ([x, y, w, h, t, f], outline) =>
  `<rect${x ? ` x="${x}" y="${y}"` : ""} width="${w}" height="${h}"${t ? ` transform="${t}"` : ""} fill="${outline ? INDIGO : f}"${outline ? ` stroke="${INDIGO}" stroke-width="${OUT * 2}" stroke-linejoin="round"` : ""}/>`;
const mark =
  struts
    .flat()
    .map((p) => rect(p, true))
    .join("") +
  struts
    .flat()
    .map((p) => rect(p, false))
    .join("");

// Mark: drawing box (14-OUT, -OUT, 176+2OUT, 290+2OUT). Word: its view box.
const H = 150; // mark height in px
const mW = 176 + 2 * OUT,
  mH = 290 + 2 * OUT,
  ms = H / mH;
const wordH = H * 0.62,
  ws = wordH / wh,
  gap = 36;
const total = mW * ms + gap + ww * ws;
const x0 = (1200 - total) / 2,
  y0 = (630 - H) / 2;

const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="630" viewBox="0 0 1200 630">
<defs><linearGradient id="wash" x1="0" y1="0" x2="0" y2="1">
<stop offset="0" stop-color="#bfdbfe"/><stop offset="0.55" stop-color="#eff6ff"/><stop offset="1" stop-color="#ffffff"/></linearGradient></defs>
<rect width="1200" height="630" fill="#ffffff"/><rect width="1200" height="630" fill="url(#wash)"/>
<g transform="translate(${x0} ${y0}) scale(${ms}) translate(${-(14 - OUT)} ${OUT})">${mark}</g>
<g transform="translate(${x0 + mW * ms + gap} ${y0 + (H - wordH) / 2}) scale(${ws}) translate(${-wx} ${-wy})"><path d="${WORD}" fill="${FACE}" stroke="${INDIGO}" stroke-width="${WOUT * 2}" stroke-linejoin="round" paint-order="stroke fill"/></g>
</svg>`;
writeFileSync("public/og.svg", svg);
execFileSync("rsvg-convert", [
  "-w",
  "1200",
  "-h",
  "630",
  "public/og.svg",
  "-o",
  "public/og.png",
]);
