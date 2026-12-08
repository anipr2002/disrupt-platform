import { describe, expect, it } from "vitest";
import { sceneKey } from "@/lib/scene/tools";
import { clickKey } from "@/panels/3d/click";
import { isScriptSaveKey } from "@/panels/user-scripts/scripts";
import {
  isEventKey,
  isExportKey,
  isTimelineKey,
  rangeEndKey,
  rangeKey,
  zoomKey,
} from "../timeline/keys";
import { isAssistantKey } from "./assistant";
import { isPaletteKey } from "./command-palette";
import { isSaveKey } from "./config";
import { isStopKey } from "./machine";
import { isShellKey } from "./shell";
import { isShortcutsKey, shortcutGroups } from "./shortcuts";
import { isSidebarKey } from "./sidebar-size";
import { isToggleListKey, type KeyPress } from "./signal-list-toggle";

/** The key press a shortcut's keys, as the sheet shows them, stand for. */
function pressOf(keys: readonly string[]): KeyPress {
  const press = {
    key: "",
    metaKey: false,
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
  };
  for (const key of keys) {
    if (key === "⌘") press.metaKey = true;
    else if (key === "⌃" || key === "Ctrl") press.ctrlKey = true;
    else if (key === "⌥" || key === "Alt") press.altKey = true;
    else if (key === "⇧" || key === "Shift") press.shiftKey = true;
    else press.key = key;
  }
  return press;
}

const keysFor = (mac: boolean, does: string) => {
  const shortcut = shortcutGroups(mac, true)
    .flatMap((group) => group.shortcuts)
    .find((s) => s.does === does);
  if (!shortcut) throw new Error(`no shortcut that does "${does}"`);
  return shortcut.keys;
};

describe("shortcutGroups", () => {
  it("should group the shortcuts by where they work", () => {
    expect(shortcutGroups(true, true).map((group) => group.title)).toEqual([
      "Everywhere",
      "Dashboards",
      "Machines",
      "Recordings",
      "Timeline",
      "3D panel",
      "User Scripts panel",
    ]);
  });

  it("should leave out the Viam pages' shortcuts while those pages are hidden", () => {
    const titles = shortcutGroups(true).map((group) => group.title);
    expect(titles).not.toContain("Machines");
    expect(titles).toContain("Dashboards");
    expect(
      shortcutGroups(false)
        .flatMap((group) => group.shortcuts)
        .map((s) => s.does),
    ).not.toContain("Save the configuration, or the Scene's build changes");
  });

  it("should write the keys with symbols on a Mac and in words elsewhere", () => {
    expect(keysFor(true, "Redo it")).toEqual(["⇧", "⌘", "Z"]);
    expect(keysFor(false, "Redo it")).toEqual(["Shift", "Ctrl", "Z"]);
    expect(keysFor(true, "Step 500 ms")).toEqual(["⌥", "←→"]);
    expect(keysFor(false, "Step 500 ms")).toEqual(["Alt", "←→"]);
  });

  it("should give every shortcut keys and words, once each", () => {
    for (const mac of [true, false]) {
      const all = shortcutGroups(mac, true).flatMap((group) => group.shortcuts);
      for (const shortcut of all) {
        expect(shortcut.keys.length).toBeGreaterThan(0);
        expect(shortcut.does.trim()).not.toBe("");
      }
      expect(new Set(all.map((s) => s.does)).size).toBe(all.length);
    }
  });

  // The sheet must say what the handlers do: each key it lists, pressed, is the key
  // the code that acts on it takes.
  it.each([true, false])("should list the keys Stop takes (Mac: %s)", (mac) => {
    expect(
      isStopKey(pressOf(keysFor(mac, "Stop everything that can move")), mac),
    ).toBe(true);
  });

  it.each([
    true,
    false,
  ])("should list the keys the palette opens with (Mac: %s)", (mac) => {
    expect(
      isPaletteKey(pressOf(keysFor(mac, "Search or run anything")), mac),
    ).toBe(true);
  });

  it.each([
    true,
    false,
  ])("should list the keys the topics or signals toggle with (Mac: %s)", (mac) => {
    expect(
      isToggleListKey(
        pressOf(keysFor(mac, "Show or hide the topics or signals")),
        mac,
      ),
    ).toBe(true);
  });

  it.each([
    true,
    false,
  ])("should list the key the shell shows with (Mac: %s)", (mac) => {
    expect(
      isShellKey(
        pressOf(keysFor(mac, "Show or hide the shell on the machine")),
      ),
    ).toBe(true);
  });

  it.each([
    true,
    false,
  ])("should list the key the assistant shows with (Mac: %s)", (mac) => {
    expect(
      isAssistantKey(pressOf(keysFor(mac, "Show or hide the assistant")), mac),
    ).toBe(true);
  });

  it.each([
    true,
    false,
  ])("should list the key the sidebar collapses with (Mac: %s)", (mac) => {
    expect(
      isSidebarKey(pressOf(keysFor(mac, "Collapse or expand the sidebar"))),
    ).toBe(true);
  });

  it.each([
    true,
    false,
  ])("should list the keys the timeline shows with (Mac: %s)", (mac) => {
    expect(
      isTimelineKey(pressOf(keysFor(mac, "Show or hide the timeline")), mac),
    ).toBe(true);
  });

  it("should list the key the User Scripts panel saves a script with", () => {
    for (const mac of [true, false]) {
      expect(
        isScriptSaveKey(
          pressOf(keysFor(mac, "Save the script and run it")),
          mac,
        ),
      ).toBe(true);
    }
  });

  it("should list the keys the 3D panel's click tools take", () => {
    expect(
      clickKey(
        pressOf(keysFor(true, "Measure between two points on the ground")),
      ),
    ).toBe("measure");
    expect(
      clickKey(pressOf(keysFor(true, "Publish a clicked point or pose"))),
    ).toBe("publish");
    expect(clickKey(pressOf(["Escape"]))).toBe("escape");
    expect(keysFor(true, "Stop measuring or publishing")).toEqual(["Esc"]);
  });

  it.each([
    true,
    false,
  ])("should list the keys a range is set and used with (Mac: %s)", (mac) => {
    const [from, to] = keysFor(mac, "Start or end a range at the playhead");
    expect(rangeEndKey(pressOf([from]))).toBe("from");
    expect(rangeEndKey(pressOf([to]))).toBe("to");
    expect(
      rangeKey(pressOf(keysFor(mac, "Zoom the tracks to the range")), mac),
    ).toBe("zoom");
    expect(
      rangeKey(pressOf(keysFor(mac, "Copy the range's start and end")), mac),
    ).toBe("copy");
    expect(rangeKey(pressOf(["Escape"]), mac)).toBe("clear");
    expect(keysFor(mac, "Let the range go")).toEqual(["Esc"]);
    expect(
      isEventKey(
        pressOf(
          keysFor(mac, "Mark an event over the range, or at the playhead"),
        ),
        mac,
      ),
    ).toBe(true);
    const exporting = pressOf(
      keysFor(mac, "Export the range to a new MCAP file"),
    );
    expect([isExportKey(exporting, mac), isEventKey(exporting, mac)]).toEqual([
      true,
      false,
    ]);
  });

  it("should list the keys the tracks zoom with", () => {
    const [zoomIn, zoomOut] = keysFor(true, "Zoom the tracks in or out");
    expect(zoomKey(pressOf([zoomIn]))).toBe("in");
    expect(zoomKey(pressOf([zoomOut]))).toBe("out");
    expect(
      zoomKey(pressOf(keysFor(true, "Show the whole time on the tracks"))),
    ).toBe("all");
  });

  it.each([
    true,
    false,
  ])("should list the keys a configuration and build mode save with (Mac: %s)", (mac) => {
    const press = pressOf(
      keysFor(mac, "Save the configuration, or the Scene's build changes"),
    );
    // The configuration editor and the Scene page's build mode both take it here.
    expect(isSaveKey(press, mac)).toBe(true);
    expect(sceneKey(press, mac)).toEqual({ kind: "save" });
  });

  it("should list the key this sheet opens with", () => {
    expect(isShortcutsKey(pressOf(keysFor(true, "Show these shortcuts")))).toBe(
      true,
    );
  });
});

describe("isShortcutsKey", () => {
  const press = (change: Partial<KeyPress>): KeyPress => ({
    key: "?",
    metaKey: false,
    ctrlKey: false,
    altKey: false,
    shiftKey: true,
    ...change,
  });

  it("should open the sheet on ?, which Shift types", () => {
    expect(isShortcutsKey(press({}))).toBe(true);
  });

  it("should leave ? with Command, Control or Option to others", () => {
    expect(isShortcutsKey(press({ metaKey: true }))).toBe(false);
    expect(isShortcutsKey(press({ ctrlKey: true }))).toBe(false);
    expect(isShortcutsKey(press({ altKey: true }))).toBe(false);
  });

  it("should not open on other keys", () => {
    expect(isShortcutsKey(press({ key: "/" }))).toBe(false);
  });
});
