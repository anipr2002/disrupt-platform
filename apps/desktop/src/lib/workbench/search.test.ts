import { describe, expect, it } from "vitest";
import { searchSignals } from "./search";

const NAMES = [
  "arm/joint0/position",
  "arm/joint0/velocity",
  "arm/joint1/position",
  "base/left_motor/current",
  "base/right_motor/current",
  "imu/acceleration/x",
];

const found = (query: string) =>
  searchSignals(NAMES, query).map((index) => NAMES[index]);

describe("searchSignals", () => {
  it("returns every signal, in order, when nothing is typed", () => {
    expect(searchSignals(NAMES, "")).toEqual([0, 1, 2, 3, 4, 5]);
  });

  it("treats spaces alone as nothing typed", () => {
    expect(searchSignals(NAMES, "   ")).toEqual([0, 1, 2, 3, 4, 5]);
  });

  it("finds signals containing the text", () => {
    expect(found("motor")).toEqual([
      "base/left_motor/current",
      "base/right_motor/current",
    ]);
  });

  it("ignores upper and lower case", () => {
    expect(found("IMU")).toEqual(found("imu"));
  });

  it("puts a name containing the text ahead of names with its letters scattered", () => {
    // "imu" is also spelled out, letter by letter, across "right_motor/current".
    expect(found("imu")[0]).toBe("imu/acceleration/x");
  });

  it("matches several words in any order", () => {
    expect(found("position joint1")).toEqual(["arm/joint1/position"]);
  });

  it("matches letters that are not next to each other", () => {
    expect(found("j0vel")).toEqual(["arm/joint0/velocity"]);
  });

  it("returns nothing when no signal matches", () => {
    expect(found("gripper")).toEqual([]);
  });

  it("still returns every match when there are too many to rank", () => {
    const many = Array.from({ length: 1_500 }, (_, n) => `motor/${n}/current`);

    expect(searchSignals(many, "current")).toHaveLength(1_500);
  });

  it("returns nothing when there are no signals", () => {
    expect(searchSignals([], "arm")).toEqual([]);
  });
});
