/**
 * Chooses where a plot's value axis puts its ticks and how they are written.
 */

/** How many decimal places are needed to write `step` exactly, up to ten. */
function decimalsOf(step: number): number {
  for (let decimals = 0; decimals <= 10; decimals++) {
    const scaled = step * 10 ** decimals;
    if (Math.abs(scaled - Math.round(scaled)) < 1e-9 * Math.max(1, scaled)) {
      return decimals;
    }
  }
  return 10;
}

/**
 * At most `maxTicks` round values between `lo` and `hi`, both included when they are
 * round themselves. Steps are 1, 2 or 5 times a power of ten.
 */
export function valueTicks(lo: number, hi: number, maxTicks: number): number[] {
  if (!Number.isFinite(lo) || !Number.isFinite(hi) || maxTicks < 1) return [];
  if (hi <= lo) return [lo];

  const span = hi - lo;
  // Start a little too fine and widen until the ticks fit.
  let power = 10 ** Math.floor(Math.log10(span / maxTicks));
  for (;;) {
    for (const digit of [1, 2, 5]) {
      const step = digit * power;
      // The tolerance keeps a limit that is itself a tick from being lost to rounding.
      const first = Math.ceil(lo / step - 1e-9);
      const last = Math.floor(hi / step + 1e-9);
      if (last - first + 1 > maxTicks) continue;

      const decimals = decimalsOf(step);
      const ticks: number[] = [];
      for (let i = first; i <= last; i++) {
        // Multiplying leaves noise like 0.30000000000000004; rounding removes it.
        ticks.push(Number((i * step).toFixed(decimals)) + 0);
      }
      return ticks;
    }
    power *= 10;
  }
}

/**
 * Writes an axis value with as many decimals as ticks `step` apart need, and no
 * more. Large values are shortened to thousands or millions, very small ones are
 * written with an exponent.
 */
export function formatValue(value: number, step: number): string {
  if (value === 0) return "0";
  const size = Math.abs(value);
  if (size >= 1e6) return `${short(value / 1e6, step / 1e6)}M`;
  if (size >= 1e4) return `${short(value / 1e3, step / 1e3)}k`;
  if (step < 1e-3) return Number(value.toPrecision(3)).toExponential();
  return short(value, step);
}

function short(value: number, step: number): string {
  const decimals = Math.min(decimalsOf(step), 6);
  return value.toLocaleString("en-US", {
    minimumFractionDigits: decimals,
    maximumFractionDigits: decimals,
  });
}
