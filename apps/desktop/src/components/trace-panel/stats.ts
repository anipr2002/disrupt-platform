/**
 * Keeps the most recent `size` measurements and answers percentiles over them, for
 * the diagnostics: how long each frame's work took, how old the data drawn was.
 *
 * Storage is fixed when it is made, so adding a value every frame allocates nothing.
 */
export class Rolling {
  private readonly values: Float64Array;
  private next = 0;
  private held = 0;

  constructor(size: number) {
    this.values = new Float64Array(Math.max(1, size));
  }

  /** How many values it holds right now, at most its size. */
  get count(): number {
    return this.held;
  }

  add(value: number): void {
    this.values[this.next] = value;
    this.next = (this.next + 1) % this.values.length;
    this.held = Math.min(this.held + 1, this.values.length);
  }

  /**
   * The `p`th percentile, 0 to 100, by nearest rank: the smallest held value that at
   * least `p` percent of the values are no larger than. Null when nothing is held.
   */
  percentile(p: number): number | null {
    if (this.held === 0) return null;
    const sorted = this.values.slice(0, this.held).sort();
    const rank = Math.max(1, Math.ceil((p / 100) * this.held));
    return sorted[rank - 1];
  }

  clear(): void {
    this.next = 0;
    this.held = 0;
  }
}
