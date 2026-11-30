/**
 * Variable Slider's rules, free of React: its settings as Foxglove keeps them, and how a
 * place along the slider becomes a value.
 */

/** Variable Slider's settings, under Foxglove's names. */
export interface SliderConfig {
  sliderProps: { min?: number; max?: number; step?: number };
  /** The variable it sets. */
  globalVariableName: string;
}

/** The slider's ends and step, made sensible: a step above zero, the ends in order. */
export function boundsOf(config: SliderConfig): {
  min: number;
  max: number;
  step: number;
} {
  const number = (value: unknown, fallback: number) =>
    typeof value === "number" && Number.isFinite(value) ? value : fallback;
  let min = number(config.sliderProps?.min, 0);
  let max = number(config.sliderProps?.max, 10);
  if (max < min) [min, max] = [max, min];
  const step = number(config.sliderProps?.step, 1);
  return { min, max, step: step > 0 ? step : 1 };
}

/** How many decimals a value on this step is written with. */
export function decimalsOf(step: number): number {
  const text = String(step);
  const exponent = text.match(/e-(\d+)$/);
  if (exponent) return Number(exponent[1]);
  const dot = text.indexOf(".");
  return dot < 0 ? 0 : text.length - dot - 1;
}

/**
 * `value` on the slider: kept between its ends, on a step from the lowest, written with
 * the decimals of the step or of the lowest end, whichever has more (0.5 to 3 in steps
 * of 1 stops at 1.5).
 */
export function snapped(
  value: number,
  bounds: { min: number; max: number; step: number },
): number {
  const { min, max, step } = bounds;
  const steps = Math.round((Math.min(max, Math.max(min, value)) - min) / step);
  const on = Math.min(max, min + steps * step);
  return Number(on.toFixed(Math.max(decimalsOf(step), decimalsOf(min))));
}

/** Where along the slider `value` is, from 0 to 1. */
export function fractionOf(
  value: number,
  bounds: { min: number; max: number },
): number {
  const span = bounds.max - bounds.min;
  if (span <= 0) return 0;
  return Math.min(1, Math.max(0, (value - bounds.min) / span));
}
