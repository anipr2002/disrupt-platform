import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { LAYOUT_FILE, saveText } from "./save-text";

const save = vi.hoisted(() => vi.fn());
const writeTextFile = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/plugin-dialog", () => ({ save }));
vi.mock("@tauri-apps/plugin-fs", () => ({ writeTextFile }));

afterEach(() => {
  vi.unstubAllGlobals();
  save.mockReset();
  writeTextFile.mockReset();
});

describe("saveText, in the desktop app", () => {
  it("writes the text where the save dialog was told, offering the file's name and kind", async () => {
    save.mockResolvedValue("/Users/me/layouts/Bench.json");

    const saved = await saveText("Bench.json", "{}", LAYOUT_FILE, true);

    expect({
      asked: save.mock.calls[0]?.[0],
      written: writeTextFile.mock.calls,
      saved,
    }).toEqual({
      asked: {
        title: "Export layout",
        defaultPath: "Bench.json",
        filters: [{ name: "Foxglove layout", extensions: ["json"] }],
      },
      written: [["/Users/me/layouts/Bench.json", "{}"]],
      saved: "/Users/me/layouts/Bench.json",
    });
  });

  it("writes nothing when the save dialog is closed", async () => {
    save.mockResolvedValue(null);

    const saved = await saveText("Bench.json", "{}", LAYOUT_FILE, true);

    expect({ written: writeTextFile.mock.calls.length, saved }).toEqual({
      written: 0,
      saved: null,
    });
  });
});

describe("saveText, in a browser", () => {
  it("downloads the text under the file's name, never asking the dialog", async () => {
    const anchor = { href: "", download: "", click: vi.fn() };
    vi.stubGlobal("document", { createElement: () => anchor });
    vi.stubGlobal("URL", {
      createObjectURL: () => "blob:layout",
      revokeObjectURL: () => {},
    });

    const saved = await saveText("Bench.json", "{}", LAYOUT_FILE, false);

    expect({
      href: anchor.href,
      download: anchor.download,
      clicked: anchor.click.mock.calls.length,
      asked: save.mock.calls.length,
      saved,
    }).toEqual({
      href: "blob:layout",
      download: "Bench.json",
      clicked: 1,
      asked: 0,
      saved: "Bench.json",
    });
  });
});

describe("the window's capabilities", () => {
  it("let it ask where to save and write only there", () => {
    const capability = JSON.parse(
      readFileSync(
        join(__dirname, "../../src-tauri/capabilities/default.json"),
        "utf8",
      ),
    ) as { permissions: unknown[] };

    expect(capability.permissions).toEqual(
      expect.arrayContaining(["dialog:allow-save", "fs:allow-write-text-file"]),
    );
  });
});
