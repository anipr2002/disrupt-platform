/**
 * A filmstrip's pictures as the canvas draws them: pixels made in Rust put on a small
 * canvas of their own, and a video keyframe decoded with WebCodecs' `VideoDecoder` (the
 * computer's own decoder, as the Image panel's video is) and drawn at the track's height.
 * Needs a browser; the rules are in `lib/timeline/film.ts`.
 */

import type { FilmPicture } from "@/lib/timeline/film";

/** A picture ready to draw, and its shape. */
export interface FilmImage {
  canvas: HTMLCanvasElement;
  /** Width over height. */
  aspect: number;
}

function canvasOf(width: number, height: number): HTMLCanvasElement {
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, width);
  canvas.height = Math.max(1, height);
  return canvas;
}

/** `picture` ready to draw at `height` device pixels, or null when it cannot be. */
export async function imageOf(
  picture: FilmPicture,
  height: number,
): Promise<FilmImage | null> {
  if (picture.kind === "pixels") {
    const canvas = canvasOf(picture.width, picture.height);
    canvas
      .getContext("2d")
      ?.putImageData(
        new ImageData(
          new Uint8ClampedArray(picture.data),
          picture.width,
          picture.height,
        ),
        0,
        0,
      );
    return { canvas, aspect: picture.width / Math.max(1, picture.height) };
  }
  return decodeKey(picture.codec, picture.data, height);
}

/** One keyframe decoded and drawn at `height`, or null where it cannot be. */
async function decodeKey(
  codec: string,
  data: Uint8Array,
  height: number,
): Promise<FilmImage | null> {
  if (typeof VideoDecoder === "undefined") return null;
  let made: FilmImage | null = null;
  const decoder = new VideoDecoder({
    output: (frame) => {
      const aspect = frame.displayWidth / Math.max(1, frame.displayHeight);
      const canvas = canvasOf(Math.round(height * aspect), height);
      canvas
        .getContext("2d")
        ?.drawImage(frame, 0, 0, canvas.width, canvas.height);
      frame.close();
      made = { canvas, aspect };
    },
    // A picture that will not decode is left out; its slot shows nothing.
    error: () => {},
  });
  try {
    decoder.configure({ codec, optimizeForLatency: true });
    decoder.decode(new EncodedVideoChunk({ type: "key", timestamp: 0, data }));
    await decoder.flush();
  } catch {
    return null;
  } finally {
    if (decoder.state !== "closed") decoder.close();
  }
  return made;
}
