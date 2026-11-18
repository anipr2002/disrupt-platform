import { describe, expect, it } from "vitest";
import { errorSentence, sentence } from "./sentence";

describe("sentence", () => {
  it("should start with a capital and end with a full stop", () => {
    expect(sentence("at most 50 alerts are kept")).toBe(
      "At most 50 alerts are kept.",
    );
  });

  it("should not add a full stop after one already there", () => {
    expect(sentence("No camera.")).toBe("No camera.");
  });

  it("should not add a full stop after a question", () => {
    expect(sentence("is it on?")).toBe("Is it on?");
  });

  it("should leave nothing as nothing", () => {
    expect(sentence("  ")).toBe("");
  });
});

describe("errorSentence", () => {
  it("should take an error's message", () => {
    expect(errorSentence(new Error("no machine is connected"))).toBe(
      "No machine is connected.",
    );
  });

  it("should take anything else as text", () => {
    expect(errorSentence("closed")).toBe("Closed.");
  });
});
