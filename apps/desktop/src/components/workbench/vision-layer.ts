/**
 * Draws what a vision service found over a camera's picture: a box around each thing,
 * with its label and confidence, and the labels for the whole picture in a corner.
 *
 * The layer is written in place as each picture arrives, like the picture's canvas,
 * so a camera at thirty pictures a second does not re-render the panel. Nothing here
 * moves: boxes are data, and they change with the picture they belong to.
 */

import type { Vision } from "@/lib/datalink/picture";
import {
  boxOf,
  confidenceText,
  contained,
  labelAbove,
  labelColour,
} from "@/lib/workbench/vision";
import { NUMBER } from "../ui/styles";

/** A label on a picture: white, so it reads over anything, with its number in mono. */
const CHIP =
  "flex items-baseline gap-1 whitespace-nowrap rounded-[4px] bg-white/90 px-1 text-[11px] leading-4 text-zinc-900 shadow-[0_0_0_1px_rgba(0,0,0,0.06),0_1px_2px_rgba(0,0,0,0.12)]";

function chip(label: string, confidence: number): HTMLElement {
  const element = document.createElement("span");
  element.className = CHIP;
  const words = document.createElement("span");
  words.className = "max-w-40 truncate";
  words.textContent = label;
  const number = document.createElement("span");
  number.className = `text-zinc-500 ${NUMBER}`;
  number.textContent = confidenceText(confidence);
  element.append(words, number);
  return element;
}

/**
 * Puts `layer` exactly over the picture `canvas` draws, which `object-contain` may
 * leave narrower or shorter than the canvas itself.
 */
export function fitLayer(layer: HTMLElement, canvas: HTMLCanvasElement): void {
  const shown = contained(
    canvas.clientWidth,
    canvas.clientHeight,
    canvas.width,
    canvas.height,
  );
  if (!shown) return;
  layer.style.left = `${canvas.offsetLeft + shown.left}px`;
  layer.style.top = `${canvas.offsetTop + shown.top}px`;
  layer.style.width = `${shown.width}px`;
  layer.style.height = `${shown.height}px`;
}

/**
 * Draws `vision` over a picture `width` × `height` pixels into `layer`, replacing what
 * was there. With null, the layer is emptied.
 */
export function drawVision(
  layer: HTMLElement,
  vision: Vision | null,
  width: number,
  height: number,
): void {
  const drawn: HTMLElement[] = [];
  for (const detection of vision?.detections ?? []) {
    const box = boxOf(detection, width, height);
    if (!box) continue;
    const outline = document.createElement("div");
    outline.dataset.testid = "vision-box";
    outline.setAttribute("role", "img");
    outline.setAttribute(
      "aria-label",
      `${detection.label} ${confidenceText(detection.confidence)}`,
    );
    outline.className =
      "absolute rounded-[2px] border-2 shadow-[0_0_0_1px_rgba(255,255,255,0.5)]";
    outline.style.left = `${box.left * 100}%`;
    outline.style.top = `${box.top * 100}%`;
    outline.style.width = `${box.width * 100}%`;
    outline.style.height = `${box.height * 100}%`;
    outline.style.borderColor = labelColour(detection.label);
    const label = chip(detection.label, detection.confidence);
    label.classList.add("absolute", "-left-0.5");
    label.classList.add(
      labelAbove(box, layer.clientHeight) ? "bottom-[calc(100%+2px)]" : "top-0",
    );
    outline.append(label);
    drawn.push(outline);
  }
  const classifications = vision?.classifications ?? [];
  if (classifications.length > 0) {
    const list = document.createElement("div");
    list.dataset.testid = "vision-labels";
    list.className =
      "absolute bottom-1.5 left-1.5 flex flex-col items-start gap-1";
    for (const c of classifications) list.append(chip(c.label, c.confidence));
    drawn.push(list);
  }
  layer.replaceChildren(...drawn);
}
