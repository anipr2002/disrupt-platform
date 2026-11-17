import { describe, expect, it } from "vitest";
import type { MachineResource } from "@/lib/datalink/client";
import {
  addShellProblem,
  endedLine,
  endedWords,
  isShellKey,
  shellServicesOf,
} from "./shell";

const resource = (api: string, name: string): MachineResource => ({
  api,
  name,
  plotted: false,
  problem: null,
});

const press = (more: Partial<Parameters<typeof isShellKey>[0]>) => ({
  key: "`",
  code: "Backquote",
  metaKey: false,
  ctrlKey: true,
  altKey: false,
  shiftKey: false,
  ...more,
});

describe("shellServicesOf", () => {
  it("lists the machine's shell services by name, and nothing else", () => {
    expect(
      shellServicesOf([
        resource("rdk:service:shell", "term"),
        resource("rdk:service:motion", "builtin"),
        resource("rdk:component:motor", "shell"),
        resource("rdk:service:shell", "bench"),
      ]),
    ).toEqual(["bench", "term"]);
  });
});

describe("isShellKey", () => {
  it("is Control and the key left of 1, on every platform", () => {
    expect(isShellKey(press({}))).toBe(true);
  });

  it("goes by the key's place, so another layout's character still counts", () => {
    expect(isShellKey(press({ key: "^" }))).toBe(true);
  });

  it("is not the key alone, or with another modifier", () => {
    expect(isShellKey(press({ ctrlKey: false }))).toBe(false);
    expect(isShellKey(press({ metaKey: true }))).toBe(false);
    expect(isShellKey(press({ altKey: true }))).toBe(false);
    expect(isShellKey(press({ shiftKey: true }))).toBe(false);
  });

  it("is not another key", () => {
    expect(isShellKey(press({ key: "k", code: "KeyK" }))).toBe(false);
  });
});

describe("endedWords", () => {
  it("says how the shell ended, as a sentence", () => {
    expect(endedWords("the shell exited")).toBe("The shell exited.");
    expect(endedWords("closed")).toBe("The shell was ended.");
    expect(endedWords("lost the machine")).toBe(
      "Lost the machine, and the shell with it.",
    );
  });

  it("passes on what viam-server said, keeping its name as it writes it", () => {
    expect(endedWords("viam-server ended the shell: gone")).toBe(
      "viam-server ended the shell: gone.",
    );
    expect(endedWords("something else")).toBe("Something else.");
  });
});

describe("endedLine", () => {
  it("is grey, on a line of its own, and says what Return does", () => {
    expect(endedLine("The shell exited.")).toBe(
      "\r\n\x1b[90mThe shell exited. Press Return for a new shell.\x1b[0m\r\n",
    );
  });
});

describe("addShellProblem", () => {
  it("is nothing when the configuration can be changed here", () => {
    expect(
      addShellProblem({ log: true, config: true, editProblem: null }),
    ).toBeNull();
  });

  it("says why the access service will not change it, as a sentence", () => {
    expect(
      addShellProblem({
        log: true,
        config: true,
        editProblem: "the file is managed by Viam's cloud",
      }),
    ).toBe("The file is managed by Viam's cloud.");
  });

  it("says the app cannot reach the configuration at all", () => {
    expect(
      addShellProblem({ log: false, config: false, editProblem: null }),
    ).toMatch(/only of a machine it runs/);
  });
});
