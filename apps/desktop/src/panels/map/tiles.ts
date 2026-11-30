/**
 * Map tiles as the panel holds them: decoded pictures kept by layer and tile, the most
 * recently drawn kept and the rest let go. Tiles are fetched through the Map processor
 * (the window may reach only the data link), which keeps them on disk; only the tiles a
 * panel shows now are asked for, nearest the centre first and a few at a time, and one
 * no longer shown is not asked for, as OpenStreetMap's tile policy asks.
 */

import type { TileId } from "./mercator";

/** How many tiles are asked for at once. */
const MOST_ASKING = 6;
/** The most pictures held: about a full screen four times over. */
const MOST_HELD = 300;
/** How long a tile that could not be had waits before it is asked for again. */
const RETRY_MS = 30_000;

/** Which tiles: the layer's name and, for a custom layer, its URL. */
export interface Layer {
  layer: string;
  url: string;
}

const keyOf = (layer: Layer, tile: TileId) =>
  `${layer.layer} ${layer.url} ${tile.z}/${tile.x}/${tile.y}`;

export class TileStore {
  private held = new Map<string, ImageBitmap>();
  private failed = new Map<string, number>();
  private asking = new Set<string>();
  private queue: { key: string; layer: Layer; tile: TileId }[] = [];
  private wanted = new Set<string>();
  private stopped = false;
  /** Why the last tile could not be had, until one is had again. */
  problem: string | null = null;

  constructor(
    private readonly fetch: (layer: Layer, tile: TileId) => Promise<unknown>,
    private readonly arrived: () => void,
  ) {}

  /** The picture of `tile`, if held; held longer for being asked for. */
  get(layer: Layer, tile: TileId): ImageBitmap | undefined {
    const key = keyOf(layer, tile);
    const bitmap = this.held.get(key);
    if (bitmap) {
      this.held.delete(key);
      this.held.set(key, bitmap);
    }
    return bitmap;
  }

  /**
   * The tiles shown now, nearest the centre first: those not held are asked for, and
   * any waiting to be asked for that are no longer shown are not.
   */
  want(layer: Layer, tiles: readonly TileId[]): void {
    const now = performance.now();
    this.wanted = new Set();
    this.queue = [];
    for (const tile of tiles) {
      const key = keyOf(layer, tile);
      this.wanted.add(key);
      if (this.held.has(key) || this.asking.has(key)) continue;
      const failedAt = this.failed.get(key);
      if (failedAt !== undefined && now - failedAt < RETRY_MS) continue;
      this.queue.push({ key, layer, tile });
    }
    this.pump();
  }

  private pump(): void {
    while (!this.stopped && this.asking.size < MOST_ASKING) {
      const next = this.queue.shift();
      if (!next) return;
      if (!this.wanted.has(next.key)) continue;
      this.asking.add(next.key);
      this.fetch(next.layer, next.tile)
        .then(async (answer) => {
          if (!(answer instanceof ArrayBuffer))
            throw new Error("the engine sent no picture");
          const bitmap = await createImageBitmap(new Blob([answer]));
          if (this.stopped) {
            bitmap.close();
            return;
          }
          this.held.set(next.key, bitmap);
          this.failed.delete(next.key);
          this.problem = null;
          this.forgetOldest();
          this.arrived();
        })
        .catch((error: unknown) => {
          this.failed.set(next.key, performance.now());
          this.problem = error instanceof Error ? error.message : String(error);
          this.arrived();
        })
        .finally(() => {
          this.asking.delete(next.key);
          this.pump();
        });
    }
  }

  private forgetOldest(): void {
    while (this.held.size > MOST_HELD) {
      const oldest = this.held.keys().next().value;
      if (oldest === undefined) return;
      this.held.get(oldest)?.close();
      this.held.delete(oldest);
    }
  }

  /** Lets every picture go and asks for nothing more. */
  dispose(): void {
    this.stopped = true;
    for (const bitmap of this.held.values()) bitmap.close();
    this.held.clear();
    this.queue = [];
  }
}
