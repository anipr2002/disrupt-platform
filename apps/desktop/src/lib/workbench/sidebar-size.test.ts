import { describe, expect, it } from "vitest";
import {
  isSidebarKey,
  parseSidebarChoice,
  sidebarAttribute,
  sidebarSize,
  splitFailing,
  toggledSidebar,
  toggleMotion,
} from "./sidebar-size";

const press = (key: string, more: Partial<Record<string, boolean>> = {}) => ({
  key,
  metaKey: false,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  ...more,
});

describe("parseSidebarChoice", () => {
  it("should read a saved choice", () => {
    expect(parseSidebarChoice("names")).toBe("names");
    expect(parseSidebarChoice("icons")).toBe("icons");
  });

  it("should leave the width to decide when nothing was saved", () => {
    expect(parseSidebarChoice(null)).toBeNull();
  });

  it("should leave the width to decide when what was saved is not a choice", () => {
    expect(parseSidebarChoice("wide")).toBeNull();
  });
});

describe("sidebarSize", () => {
  it("should show names in a wide window when nobody has chosen", () => {
    expect(sidebarSize(null, true)).toBe("names");
  });

  it("should show icons in a narrow window when nobody has chosen", () => {
    expect(sidebarSize(null, false)).toBe("icons");
  });

  it("should keep the person's choice at any width", () => {
    expect(sidebarSize("icons", true)).toBe("icons");
    expect(sidebarSize("names", false)).toBe("names");
  });
});

describe("toggledSidebar", () => {
  it("should collapse names shown by the width", () => {
    expect(toggledSidebar(null, true)).toBe("icons");
  });

  it("should expand icons shown by the width", () => {
    expect(toggledSidebar(null, false)).toBe("names");
  });

  it("should turn a choice the other way whatever the width", () => {
    expect(toggledSidebar("icons", true)).toBe("names");
    expect(toggledSidebar("names", false)).toBe("icons");
  });
});

describe("sidebarAttribute", () => {
  it("should hand the stylesheet the choice", () => {
    expect(sidebarAttribute("icons")).toBe("icons");
    expect(sidebarAttribute("names")).toBe("names");
  });

  it("should leave it to the stylesheet's width rule with no choice", () => {
    expect(sidebarAttribute(null)).toBe("auto");
  });
});

describe("isSidebarKey", () => {
  it("should take [ alone", () => {
    expect(isSidebarKey(press("["))).toBe(true);
  });

  it("should take [ typed with Alt, as some layouts type it", () => {
    expect(isSidebarKey(press("[", { altKey: true }))).toBe(true);
  });

  it("should leave [ with Command or Control to the app and the system", () => {
    expect(isSidebarKey(press("[", { metaKey: true }))).toBe(false);
    expect(isSidebarKey(press("[", { ctrlKey: true }))).toBe(false);
  });

  it("should leave ] and other keys alone", () => {
    expect(isSidebarKey(press("]"))).toBe(false);
    expect(isSidebarKey(press("{", { shiftKey: true }))).toBe(false);
  });
});

describe("toggleMotion", () => {
  it("should morph the rail after a click with the pointer", () => {
    expect(toggleMotion(1)).toBe("slide");
    expect(toggleMotion(2)).toBe("slide");
  });

  it("should change it at once when the button is pressed from the keyboard", () => {
    expect(toggleMotion(0)).toBe("instant");
  });
});

describe("splitFailing", () => {
  it("should keep the count apart from the words that go when collapsed", () => {
    expect(splitFailing("2 failing")).toEqual({
      count: "2",
      words: " failing",
    });
    expect(splitFailing("12 failing")).toEqual({
      count: "12",
      words: " failing",
    });
  });

  it("should keep words with no count whole", () => {
    expect(splitFailing("failing")).toEqual({ count: "failing", words: "" });
  });
});
