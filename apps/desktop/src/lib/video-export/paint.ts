/**
 * Paints an element of the page, the dashboard, into a canvas at a given size: one
 * frame of a video.
 *
 * Tauri has no snapshot of its webview that works on macOS and Linux alike, and the
 * browsers the tests drive have none either, so the page is painted here from what the
 * browser has laid out (`crates/video-export`'s top says why). In the element's own
 * order:
 *
 * - backgrounds, borders and the rings the app draws hairlines with, with rounded
 *   corners;
 * - every canvas, 2D or WebGL, copied at its place and size (a WebGL one drawn again
 *   first, `redraw.ts`); pictures and icons (`svg`, drawn as images);
 * - text, line by line where the page wrapped it, in its computed font and colour;
 *   a field's value;
 * - clipped where an element hides what overflows it, and faded by its opacity.
 *
 * Shadows with a blur, gradients, transforms and `z-index` are not painted: the
 * dashboard draws none of them, and its data is in its canvases. The rules are in
 * `paint-rules.ts`, tested on their own.
 */

import {
  baseline,
  type CharBox,
  fontOf,
  keepsSpaces,
  linesOf,
  paints,
  px,
  radius,
  rings,
  shownText,
  transformed,
} from "./paint-rules";
import { redrawNow } from "./redraw";

type Context = CanvasRenderingContext2D;

/** Icons drawn as images, kept by their markup, so each is decoded once. */
const icons = new Map<string, HTMLImageElement | null>();

/** The markup of `svg` with `currentColor` made its computed colour. */
function iconMarkup(svg: SVGSVGElement): string {
  const copy = svg.cloneNode(true) as SVGSVGElement;
  const rect = svg.getBoundingClientRect();
  copy.setAttribute("xmlns", "http://www.w3.org/2000/svg");
  copy.setAttribute("width", `${rect.width}`);
  copy.setAttribute("height", `${rect.height}`);
  copy.setAttribute("color", getComputedStyle(svg).color);
  // Each part's computed fill, stroke and opacity, since classes do not travel.
  const originals = svg.querySelectorAll<SVGElement>("*");
  copy.querySelectorAll<SVGElement>("*").forEach((part, i) => {
    const original = originals[i];
    if (!original) return;
    const style = getComputedStyle(original);
    part.setAttribute("fill", style.fill);
    part.setAttribute("stroke", style.stroke);
    if (style.opacity !== "1") part.setAttribute("opacity", style.opacity);
    if (style.fillOpacity !== "1")
      part.setAttribute("fill-opacity", style.fillOpacity);
  });
  return new XMLSerializer().serializeToString(copy);
}

function loadIcon(markup: string): Promise<void> {
  if (icons.has(markup)) return Promise.resolve();
  return new Promise((done) => {
    const image = new Image();
    image.onload = () => {
      icons.set(markup, image);
      done();
    };
    image.onerror = () => {
      icons.set(markup, null);
      done();
    };
    image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(markup)}`;
  });
}

/** Paints a box's outline as a path, with its corners rounded as the style says. */
function boxPath(
  g: Context,
  x: number,
  y: number,
  w: number,
  h: number,
  style: CSSStyleDeclaration,
  inset = 0,
): void {
  const r = (corner: string) =>
    Math.max(0, radius(corner, w + inset * 2, h + inset * 2) - inset);
  g.beginPath();
  g.roundRect(x, y, w, h, [
    r(style.borderTopLeftRadius),
    r(style.borderTopRightRadius),
    r(style.borderBottomRightRadius),
    r(style.borderBottomLeftRadius),
  ]);
}

/** Paints the dashboard's element `root` into `g`, which is `width` × `height`. */
export async function paintElement(
  root: HTMLElement,
  g: Context,
  width: number,
  height: number,
): Promise<void> {
  const area = root.getBoundingClientRect();
  // Icons first, since drawing an image must wait for it to decode.
  const svgs = [...root.querySelectorAll<SVGSVGElement>("svg")].filter(
    (svg) => svg.getBoundingClientRect().width > 0,
  );
  const markups = new Map<SVGSVGElement, string>();
  for (const svg of svgs) markups.set(svg, iconMarkup(svg));
  await Promise.all([...new Set(markups.values())].map(loadIcon));

  g.save();
  g.setTransform(1, 0, 0, 1, 0, 0);
  g.fillStyle = backgroundBehind(root);
  g.fillRect(0, 0, width, height);
  const sx = width / area.width;
  const sy = height / area.height;
  g.setTransform(sx, 0, 0, sy, -area.left * sx, -area.top * sy);
  g.textBaseline = "alphabetic";
  const range = document.createRange();
  paintBox(root, g, 1, { area, range, markups });
  g.restore();
}

/** The colour behind `element`: its own or its nearest ancestor's, else white. */
function backgroundBehind(element: HTMLElement): string {
  for (let at: Element | null = element; at; at = at.parentElement) {
    const color = getComputedStyle(at).backgroundColor;
    if (paints(color)) return color;
  }
  return "#ffffff";
}

interface Painting {
  area: DOMRect;
  range: Range;
  markups: Map<SVGSVGElement, string>;
}

function paintBox(
  element: Element,
  g: Context,
  alpha: number,
  painting: Painting,
): void {
  const style = getComputedStyle(element);
  if (style.display === "none" || style.visibility === "hidden") return;
  const opacity = alpha * Number.parseFloat(style.opacity || "1");
  if (opacity <= 0) return;
  const rect = element.getBoundingClientRect();
  const { area } = painting;
  const outside =
    rect.right < area.left ||
    rect.left > area.right ||
    rect.bottom < area.top ||
    rect.top > area.bottom;
  const clips = style.overflowX !== "visible" || style.overflowY !== "visible";
  if (outside && clips) return;
  g.globalAlpha = opacity;

  const { left: x, top: y, width: w, height: h } = rect;
  if (w > 0 && h > 0) {
    if (paints(style.backgroundColor)) {
      g.fillStyle = style.backgroundColor;
      boxPath(g, x, y, w, h, style);
      g.fill();
    }
    for (const ring of rings(style.boxShadow)) {
      const s = ring.spread;
      g.strokeStyle = ring.color;
      g.lineWidth = s;
      if (ring.inset)
        boxPath(g, x + s / 2, y + s / 2, w - s, h - s, style, s / 2);
      else boxPath(g, x - s / 2, y - s / 2, w + s, h + s, style, -s / 2);
      g.stroke();
    }
    paintBorders(g, rect, style);
  }

  if (element instanceof HTMLCanvasElement) {
    if (w > 0 && h > 0 && element.width > 0 && element.height > 0) {
      redrawNow(element);
      g.drawImage(element, x, y, w, h);
    }
    return;
  }
  if (element instanceof HTMLImageElement) {
    if (element.complete && element.naturalWidth > 0)
      g.drawImage(element, x, y, w, h);
    return;
  }
  if (element instanceof HTMLVideoElement) {
    if (element.readyState >= 2) g.drawImage(element, x, y, w, h);
    return;
  }
  if (element instanceof SVGSVGElement) {
    const markup = painting.markups.get(element);
    const icon = markup ? icons.get(markup) : null;
    if (icon) g.drawImage(icon, x, y, w, h);
    return;
  }
  if (
    element instanceof HTMLInputElement ||
    element instanceof HTMLTextAreaElement
  ) {
    const shown =
      element instanceof HTMLInputElement &&
      (element.type === "checkbox" || element.type === "radio")
        ? ""
        : element.value || element.placeholder;
    if (shown) {
      const pad = px(style.paddingLeft) + px(style.borderLeftWidth);
      g.font = fontOf(style);
      g.fillStyle = element.value
        ? style.color
        : (getComputedStyle(element, "::placeholder").color ?? style.color);
      const m = g.measureText("Hg");
      g.save();
      g.beginPath();
      g.rect(x, y, w, h);
      g.clip();
      g.fillText(
        shown,
        x + pad,
        baseline(y, h, m.fontBoundingBoxAscent, m.fontBoundingBoxDescent),
      );
      g.restore();
    }
    return;
  }

  if (clips) {
    g.save();
    const bl = px(style.borderLeftWidth);
    const bt = px(style.borderTopWidth);
    boxPath(
      g,
      x + bl,
      y + bt,
      w - bl - px(style.borderRightWidth),
      h - bt - px(style.borderBottomWidth),
      style,
    );
    g.clip();
  }
  for (const child of element.childNodes) {
    if (child.nodeType === Node.TEXT_NODE) {
      g.globalAlpha = opacity;
      paintText(child as Text, style, g, painting.range);
    } else if (child instanceof Element) {
      paintBox(child, g, opacity, painting);
    }
  }
  if (clips) g.restore();
}

function paintBorders(
  g: Context,
  rect: DOMRect,
  style: CSSStyleDeclaration,
): void {
  const sides = [
    ["Top", rect.left, rect.top, rect.width, px(style.borderTopWidth)],
    [
      "Bottom",
      rect.left,
      rect.bottom - px(style.borderBottomWidth),
      rect.width,
      px(style.borderBottomWidth),
    ],
    ["Left", rect.left, rect.top, px(style.borderLeftWidth), rect.height],
    [
      "Right",
      rect.right - px(style.borderRightWidth),
      rect.top,
      px(style.borderRightWidth),
      rect.height,
    ],
  ] as const;
  for (const [side, x, y, w, h] of sides) {
    if (w <= 0 || h <= 0) continue;
    const kind = style.getPropertyValue(`border-${side.toLowerCase()}-style`);
    const color = style.getPropertyValue(`border-${side.toLowerCase()}-color`);
    if (kind === "none" || kind === "hidden" || !paints(color)) continue;
    g.fillStyle = color;
    g.fillRect(x, y, w, h);
  }
}

function paintText(
  node: Text,
  style: CSSStyleDeclaration,
  g: Context,
  range: Range,
): void {
  const text = node.data;
  const keep = keepsSpaces(style.whiteSpace);
  if (!keep && text.trim() === "") return;
  range.selectNodeContents(node);
  const boxes = range.getClientRects();
  if (boxes.length === 0) return;
  g.font = fontOf(style);
  g.fillStyle = style.color;
  if ("letterSpacing" in g)
    (g as Context & { letterSpacing: string }).letterSpacing =
      style.letterSpacing === "normal" ? "0px" : style.letterSpacing;
  const m = g.measureText("Hg");
  const ascent = m.fontBoundingBoxAscent;
  const descent = m.fontBoundingBoxDescent;
  const draw = (words: string, left: number, top: number, height: number) => {
    const shown = transformed(shownText(words, keep), style.textTransform);
    if (shown === "") return;
    g.fillText(shown, left, baseline(top, height, ascent, descent));
  };
  // One line: drawn whole at its box. Several: split where the page broke them.
  if (boxes.length === 1) {
    const box = boxes[0];
    // Leading spaces collapsed away still start the box where the first glyph is.
    draw(text, box.left, box.top, box.height);
    return;
  }
  const chars: (CharBox | null)[] = [];
  for (let i = 0; i < text.length; i++) {
    range.setStart(node, i);
    range.setEnd(node, i + 1);
    const box = range.getBoundingClientRect();
    chars.push(box.width === 0 && box.height === 0 ? null : box);
  }
  for (const line of linesOf(chars)) {
    draw(text.slice(line.start, line.end), line.left, line.top, line.height);
  }
}
