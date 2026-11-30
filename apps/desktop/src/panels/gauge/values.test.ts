import { describe, expect, it } from "vitest";
import { dialNumber, fractionOf } from "./dial";
import { valueNumber, valueText } from "./values";

// The engine sends numbers JSON cannot hold as their names, as JavaScript writes them
// (`disrupt_decode::non_finite_name`), so they read back as the numbers they are.
describe("values JSON cannot hold", () => {
  it("should read back as the numbers they name", () => {
    expect(valueNumber("Infinity")).toBe(Number.POSITIVE_INFINITY);
    expect(valueNumber("-Infinity")).toBe(Number.NEGATIVE_INFINITY);
    expect(valueNumber("NaN")).toBeNaN();
  });

  it("should be shown by name in Table and Indicator", () => {
    expect(valueText("Infinity")).toBe("Infinity");
    expect(valueText("-Infinity")).toBe("-Infinity");
    expect(valueText("NaN")).toBe("NaN");
  });

  it("should hold the gauge's needle at the end it is past, and say so", () => {
    const infinity = valueNumber("Infinity") ?? 0;
    const negative = valueNumber("-Infinity") ?? 0;

    expect(fractionOf(infinity, 0, 100)).toBe(1);
    expect(fractionOf(negative, 0, 100)).toBe(0);
    expect(dialNumber(infinity, 0, 100)).toBe("Infinity");
    expect(dialNumber(negative, 0, 100)).toBe("-Infinity");
  });

  it("should not take Rust's spelling for a number", () => {
    expect(valueNumber("inf")).toBeNull();
  });
});
