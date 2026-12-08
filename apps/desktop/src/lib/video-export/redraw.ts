/**
 * WebGL canvases that can draw again on demand, for the frame painter.
 *
 * A WebGL canvas made without `preserveDrawingBuffer` (the 3D panel's, for speed) may
 * read back blank once the browser has shown it. So a panel drawing with WebGL says
 * how to draw it again, and the painter does so in the same task, just before copying
 * the canvas, which then still holds the picture.
 */

const redraws = new WeakMap<HTMLCanvasElement, () => void>();

/** Says how to draw `canvas` again at once; gives back how to stop. */
export function redrawsWith(
  canvas: HTMLCanvasElement,
  draw: () => void,
): () => void {
  redraws.set(canvas, draw);
  return () => {
    if (redraws.get(canvas) === draw) redraws.delete(canvas);
  };
}

/** Draws `canvas` again, if it said how. */
export function redrawNow(canvas: HTMLCanvasElement): void {
  redraws.get(canvas)?.();
}
