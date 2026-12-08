import { describe, expect, it } from "vitest";
import { rangeActions } from "./range-actions";

const ids = (recording: boolean, assistant: boolean) =>
  rangeActions({ recording, assistant }, true).map((a) => a.id);

describe("rangeActions", () => {
  it("should offer a recording's range every action, asking the assistant after the exports", () => {
    expect(ids(true, true)).toEqual([
      "zoom",
      "copy",
      "event",
      "export",
      "video",
      "ask",
    ]);
  });

  it("should offer a live source's range no event or export of either kind, which need a recording", () => {
    expect(ids(false, true)).toEqual(["zoom", "copy", "ask"]);
  });

  it("should leave out asking where there is no assistant to ask", () => {
    expect(ids(true, false)).not.toContain("ask");
  });

  it("should write shortcuts for the keyboard in use", () => {
    const mac = rangeActions({ recording: true, assistant: true }, true);
    const other = rangeActions({ recording: true, assistant: true }, false);
    expect(mac.find((a) => a.id === "export")?.shortcut).toBe("⇧⌘E");
    expect(other.find((a) => a.id === "export")?.shortcut).toBe("Ctrl+Shift+E");
    expect(other.find((a) => a.id === "copy")?.shortcut).toBe("Ctrl+C");
    expect(mac.find((a) => a.id === "ask")?.shortcut).toBeUndefined();
  });
});
