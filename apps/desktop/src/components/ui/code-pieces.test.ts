import { describe, expect, it } from "vitest";
import { codePieces } from "./code-pieces";

const words = (text: string) => ({ code: false, text });
const code = (text: string) => ({ code: true, text });

describe("codePieces", () => {
  it("should set a backticked name as code between the words around it", () => {
    expect(codePieces("`foxglove_bridge` keeps 1 of `/tf`.")).toEqual([
      code("foxglove_bridge"),
      words(" keeps 1 of "),
      code("/tf"),
      words("."),
    ]);
  });

  it("should leave a message with no backticks as words", () => {
    expect(codePieces("Nothing is listening")).toEqual([
      words("Nothing is listening"),
    ]);
  });

  it("should pair backticks in turn", () => {
    expect(codePieces("a ` b `c` d `")).toEqual([
      words("a "),
      code(" b "),
      words("c"),
      code(" d "),
    ]);
  });

  it("should leave a lone backtick as it is", () => {
    expect(codePieces("`a` and `b")).toEqual([code("a"), words(" and `b")]);
  });

  it("should drop an empty pair of backticks", () => {
    expect(codePieces("x``y")).toEqual([words("x"), words("y")]);
  });

  it("should give nothing for an empty message", () => {
    expect(codePieces("")).toEqual([]);
  });
});
