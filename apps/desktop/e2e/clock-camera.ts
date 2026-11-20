import type { Page } from "@playwright/test";

/**
 * Reading the pictures of Disrupt's clock camera (`disrupt:sim:clockcamera`, in
 * `modules/robot/clockcamera`) back off the screen. Each of its pictures holds the
 * moment it was taken, in milliseconds since 1970, as a code of black and white cells
 * in its top half; `picture.go` there defines it, and this must read it the same way.
 *
 * `installClockReader` puts `window.__readClock(canvas)` in every page: the time the
 * picture on that canvas was taken, or null when the canvas holds no such picture or
 * it reads wrongly. The canvas must be drawn at the picture's own size, as the camera
 * views draw it.
 */
export async function installClockReader(page: Page) {
  await page.addInitScript(() => {
    const ROWS = 4;
    const COLUMNS = 12;
    const TIME_BITS = 44;
    const CHECK_BITS = 4;
    const check = (ms: number) => {
      let sum = 0;
      for (let i = 0; i < TIME_BITS / 4; i++) {
        sum += Math.floor(ms / 16 ** i) % 16;
      }
      return sum % 16;
    };
    (window as unknown as Record<string, unknown>).__readClock = (
      canvas: HTMLCanvasElement,
    ): number | null => {
      const width = canvas.width;
      const height = canvas.height;
      const context = canvas.getContext("2d", { willReadFrequently: true });
      if (!context) return null;
      const band = Math.floor(height / 2);
      const pixels = context.getImageData(0, 0, width, band).data;
      let word = 0;
      for (let i = 0; i < ROWS * COLUMNS; i++) {
        const row = Math.floor(i / COLUMNS);
        const column = i % COLUMNS;
        const x = Math.floor(
          (Math.floor((column * width) / COLUMNS) +
            Math.floor(((column + 1) * width) / COLUMNS)) /
            2,
        );
        const y = Math.floor(
          (Math.floor((row * band) / ROWS) +
            Math.floor(((row + 1) * band) / ROWS)) /
            2,
        );
        const at = (y * width + x) * 4;
        const grey =
          0.299 * pixels[at] + 0.587 * pixels[at + 1] + 0.114 * pixels[at + 2];
        word = word * 2 + (grey >= 128 ? 1 : 0);
      }
      const ms = Math.floor(word / 2 ** CHECK_BITS);
      return word % 2 ** CHECK_BITS === check(ms) ? ms : null;
    };
  });
}

/** The time the clock camera's picture on `testId`'s canvas was taken, or null. */
export const clockOn = (page: Page, testId: string) =>
  page.evaluate((id) => {
    const canvas = document.querySelector(`[data-testid="${id}"]`);
    if (!(canvas instanceof HTMLCanvasElement)) return null;
    return (
      window as unknown as {
        __readClock: (c: HTMLCanvasElement) => number | null;
      }
    ).__readClock(canvas);
  }, testId);
