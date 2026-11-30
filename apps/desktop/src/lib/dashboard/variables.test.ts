import { describe, expect, it, vi } from "vitest";
import {
  isVariableName,
  kindOf,
  readVariables,
  resolvePath,
  sameVariables,
  textOfValue,
  VariableStore,
  valueOfText,
  variablesIn,
} from "./variables";

describe("readVariables", () => {
  it("should keep every named value of an object", () => {
    expect(readVariables({ i: 2, robot: "a", on: true, list: [1] })).toEqual({
      i: 2,
      robot: "a",
      on: true,
      list: [1],
    });
  });

  it("should read nothing from what is not an object", () => {
    expect(readVariables(null)).toEqual({});
    expect(readVariables([1, 2])).toEqual({});
    expect(readVariables("i=2")).toEqual({});
  });

  it("should leave out a variable with no name", () => {
    expect(readVariables({ "": 1, i: 2 })).toEqual({ i: 2 });
  });
});

describe("variablesIn", () => {
  it("should list each variable a path names once, in order", () => {
    expect(variablesIn("/a.items[$i].v{id==$robot}.@mul($i)")).toEqual([
      "i",
      "robot",
    ]);
  });

  it("should not take a dollar inside quoted text as a variable", () => {
    expect(variablesIn('/a{name=="$x"}."$y"')).toEqual([]);
  });

  it("should not take a dollar without a name as a variable", () => {
    expect(variablesIn("/a[$].b[$1]")).toEqual([]);
  });
});

describe("resolvePath", () => {
  it("should leave a path without variables as written", () => {
    expect(resolvePath("/a.b[0]", { i: 1 })).toBe("/a.b[0]");
  });

  it("should write a whole number where an index takes it", () => {
    expect(resolvePath("/a.items[$i]", { i: 2 })).toBe("/a.items[2]");
  });

  it("should write a slice's bounds from their variables", () => {
    expect(resolvePath("/a.items[$start:$end]", { start: 1, end: "3" })).toBe(
      "/a.items[1:3]",
    );
  });

  it("should leave an index whose value is not a whole number as its name", () => {
    expect(resolvePath("/a[$i]", { i: 1.5 })).toBe("/a[$i]");
    expect(resolvePath("/a[$i]", { i: "two" })).toBe("/a[$i]");
  });

  it("should leave a variable not set as its name", () => {
    expect(resolvePath("/a[$i]", {})).toBe("/a[$i]");
  });

  it("should quote text where a filter compares with it", () => {
    expect(resolvePath("/a{id==$robot}", { robot: "r1" })).toBe('/a{id=="r1"}');
  });

  it("should quote text holding a double quote with single quotes", () => {
    expect(resolvePath("/a{id==$robot}", { robot: 'say "hi"' })).toBe(
      `/a{id=='say "hi"'}`,
    );
  });

  it("should leave text holding both quotes as its name, since FoxQL has no escapes", () => {
    expect(resolvePath("/a{id==$robot}", { robot: `"it's"` })).toBe(
      "/a{id==$robot}",
    );
  });

  it("should write numbers and booleans bare in a filter", () => {
    expect(resolvePath("/a{n==$n}{on==$on}", { n: 3, on: false })).toBe(
      "/a{n==3}{on==false}",
    );
  });

  it("should write a number where a function takes it, and nothing else", () => {
    expect(resolvePath("/a.x.@mul($k)", { k: 0.5 })).toBe("/a.x.@mul(0.5)");
    expect(resolvePath("/a.x.@mul($k)", { k: "2" })).toBe("/a.x.@mul($k)");
  });

  it("should leave a variable outside brackets as its name", () => {
    expect(resolvePath("/a.$i", { i: 1 })).toBe("/a.$i");
  });

  it("should leave a variable in single quotes in a filter alone", () => {
    expect(resolvePath("/a{name=='$i'}[$i]", { i: 1 })).toBe(
      "/a{name=='$i'}[1]",
    );
  });

  it("should read a variable by the bracket it is in, after nested brackets close", () => {
    expect(resolvePath("/a{b[$i]==$v}", { i: 0, v: "r1" })).toBe(
      '/a{b[0]=="r1"}',
    );
  });

  it("should not read a variable the variables inherit", () => {
    const inherited = Object.create({ i: 1 }) as Record<string, unknown>;

    expect(resolvePath("/a[$i]", inherited)).toBe("/a[$i]");
  });

  it("should read a single quote outside a filter as no quote", () => {
    expect(resolvePath("/a.b'[$i]", { i: 1 })).toBe("/a.b'[1]");
  });
});

describe("sameVariables", () => {
  it("should hold sets with the same values the same, in any order", () => {
    expect(sameVariables({ a: [1], b: 2 }, { b: 2, a: [1] })).toBe(true);
  });

  it("should hold sets with a value changed different", () => {
    expect(sameVariables({ a: 1 }, { a: 2 })).toBe(false);
  });

  it("should hold sets with different names different, even of one size", () => {
    expect(sameVariables({ a: 1 }, { b: 1 })).toBe(false);
    expect(sameVariables({ a: 1 }, { a: 1, b: 1 })).toBe(false);
  });
});

describe("VariableStore", () => {
  it("should set those named and keep the rest", () => {
    const store = new VariableStore();
    store.replace({ a: 1, b: 2 });

    store.set({ b: 3, c: 4 });

    expect(store.get()).toEqual({ a: 1, b: 3, c: 4 });
  });

  it("should take a variable away when set to undefined", () => {
    const store = new VariableStore();
    store.replace({ a: 1, b: 2 });

    store.set({ a: undefined });

    expect(Object.keys(store.get())).toEqual(["b"]);
  });

  it("should tell listeners and keep a change made here with the dashboard", () => {
    const store = new VariableStore();
    const listener = vi.fn();
    store.onChange = vi.fn();
    store.subscribe(listener);

    store.set({ a: 1 });

    expect(listener).toHaveBeenCalledTimes(1);
    expect(store.onChange).toHaveBeenCalledWith({ a: 1 });
  });

  it("should tell nobody when a set changes nothing", () => {
    const store = new VariableStore();
    store.replace({ a: 1 });
    const listener = vi.fn();
    store.onChange = vi.fn();
    store.subscribe(listener);

    store.set({ a: 1, "": 5 });

    expect(listener).not.toHaveBeenCalled();
    expect(store.onChange).not.toHaveBeenCalled();
  });

  it("should tell listeners of what the dashboard holds, without keeping it again", () => {
    const store = new VariableStore();
    const listener = vi.fn();
    store.onChange = vi.fn();
    store.subscribe(listener);

    store.replace({ a: 1 });

    expect(listener).toHaveBeenCalledTimes(1);
    expect(store.onChange).not.toHaveBeenCalled();
    expect(store.get()).toEqual({ a: 1 });
  });

  it("should tell a listener no more once it stops listening", () => {
    const store = new VariableStore();
    const listener = vi.fn();
    const stop = store.subscribe(listener);

    stop();
    store.set({ a: 1 });

    expect(listener).not.toHaveBeenCalled();
  });
});

describe("kindOf", () => {
  it("should name each kind of value as the Variables list says it", () => {
    expect([1, true, "a", [1], null, { x: 1 }].map(kindOf)).toEqual([
      "number",
      "boolean",
      "text",
      "list",
      "null",
      "object",
    ]);
  });
});

describe("valueOfText", () => {
  it("should read JSON as JSON", () => {
    expect(valueOfText(" 2 ")).toBe(2);
    expect(valueOfText("true")).toBe(true);
    expect(valueOfText('"a"')).toBe("a");
    expect(valueOfText('{"x": [1, 2]}')).toEqual({ x: [1, 2] });
  });

  it("should read text that is not JSON as typed, needing no quotes", () => {
    expect(valueOfText("robot1")).toBe("robot1");
  });

  it("should read nothing typed as empty text", () => {
    expect(valueOfText("   ")).toBe("");
  });
});

describe("textOfValue", () => {
  it("should write text bare where it reads back as the same text", () => {
    expect(textOfValue("robot1")).toBe("robot1");
  });

  it("should quote text that would read back as something else", () => {
    expect(textOfValue("2")).toBe('"2"');
    expect(textOfValue("true")).toBe('"true"');
  });

  it("should quote text written in quotes, which would read back without them", () => {
    expect(textOfValue('"a"')).toBe('"\\"a\\""');
  });

  it("should write other values as JSON", () => {
    expect(textOfValue([1, 2])).toBe("[1,2]");
    expect(textOfValue({ x: 1 })).toBe('{"x":1}');
    expect(textOfValue(undefined)).toBe("");
  });

  it("should read back what it writes", () => {
    for (const value of ["robot1", "2", 2, true, [1, "a"], { x: null }])
      expect(valueOfText(textOfValue(value))).toEqual(value);
  });
});

describe("isVariableName", () => {
  it("should take a name a path can write as $name", () => {
    expect(isVariableName("robot_1")).toBe(true);
    expect(isVariableName("_i")).toBe(true);
  });

  it("should refuse a name a path cannot write", () => {
    expect(isVariableName("")).toBe(false);
    expect(isVariableName("1robot")).toBe(false);
    expect(isVariableName("robot-1")).toBe(false);
  });
});
