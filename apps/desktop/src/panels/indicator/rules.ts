/**
 * The rules of Indicator, free of React: Foxglove's settings, and which rule a value
 * meets, compared as Foxglove compares it.
 */

export type Operator = "==" | "<" | "<=" | ">" | ">=";

/** One rule: when the value compares so with `rawValue`, show `color` and `label`. */
export interface IndicatorRule {
  operator: Operator;
  rawValue: string;
  color: string;
  label: string;
}

/** Foxglove's settings for its Indicator panel. */
export interface IndicatorConfig {
  path: string;
  style: "bulb" | "background";
  fallbackColor: string;
  fallbackLabel: string;
  rules: IndicatorRule[];
}

/**
 * The first rule `value` meets, in order. A boolean is compared with `true` or
 * `false`, a number with the rule's value read as a number, text as text.
 */
export function matchingRule(
  value: unknown,
  rules: readonly IndicatorRule[],
): IndicatorRule | null {
  for (const rule of rules) {
    let left: number | string | boolean;
    let right: number | string | boolean;
    if (typeof value === "boolean") {
      left = value;
      right = rule.rawValue.trim().toLowerCase() === "true";
    } else if (typeof value === "number") {
      left = value;
      right = Number(rule.rawValue);
      if (Number.isNaN(right)) continue;
    } else if (typeof value === "string") {
      left = value;
      right = rule.rawValue;
    } else {
      continue;
    }
    if (compare(left, rule.operator, right)) return rule;
  }
  return null;
}

function compare(
  left: number | string | boolean,
  operator: Operator,
  right: number | string | boolean,
): boolean {
  switch (operator) {
    case "==":
      return left === right;
    case "<":
      return left < right;
    case "<=":
      return left <= right;
    case ">":
      return left > right;
    case ">=":
      return left >= right;
  }
}

/** Dark text or white, whichever reads better on `colour`. */
export function textOn(colour: string): string {
  const hex = colour.replace("#", "");
  const full = hex.length === 3 ? [...hex].map((c) => c + c).join("") : hex;
  const [r, g, b] = [0, 2, 4].map(
    (i) => Number.parseInt(full.slice(i, i + 2), 16) / 255,
  );
  if ([r, g, b].some(Number.isNaN)) return "#18181b";
  const luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return luminance > 0.55 ? "#18181b" : "#ffffff";
}
