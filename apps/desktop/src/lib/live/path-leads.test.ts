import { describe, expect, it, vi } from "vitest";
import type { PathCheck } from "./bridge";
import {
  type Choice,
  choiceRows,
  fieldsOf,
  firstSteps,
  fits,
  highlightedRow,
  leadOf,
  nextUsable,
  type PathAsk,
  problemFor,
  type Row,
  reachOf,
  rowsOf,
  taking,
  typingTopic,
  unusable,
} from "./path-leads";

const check = (
  text: string,
  suggestions: [string, string][],
  change: Partial<PathCheck> = {},
): PathCheck => ({
  problem: null,
  typeName: null,
  replace: [0, text.length],
  suggestions: suggestions.map(([t, detail]) => ({ text: t, detail })),
  ...change,
});

const row = (change: Partial<Row>): Row => ({
  label: "x",
  detail: "",
  next: "x",
  reach: "number",
  usable: true,
  ...change,
});

/** Each test gets schemas of its own: what fields a path has is cached by schema. */
let schemas = 0;
const freshSchema = () => `test_msgs/S${++schemas}`;

/** A source whose messages hold `tree`: each path's fields, by the path. */
const asking = (tree: Record<string, [string, string][]>) =>
  vi.fn<PathAsk>((text) => {
    const path = text.replace(/\.$/, "");
    return Promise.resolve(check(text, tree[path] ?? []));
  });

describe("reachOf", () => {
  it("should read numbers and booleans as one number", () => {
    for (const t of ["float64", "int32", "uint8", "bool", "number", "byte"])
      expect(reachOf(t)).toBe("number");
  });

  it("should read strings as text", () => {
    expect(reachOf("string")).toBe("text");
    expect(reachOf("wstring")).toBe("text");
  });

  it("should read a type ending in brackets as an array", () => {
    expect(reachOf("float64[]")).toBe("array");
    expect(reachOf("geometry_msgs/Point[3]")).toBe("array");
  });

  it("should read anything else as a message with fields", () => {
    expect(reachOf("geometry_msgs/Pose")).toBe("message");
    expect(reachOf("time")).toBe("message");
  });
});

describe("typingTopic", () => {
  it("should hold while the text is only a topic's name", () => {
    expect(typingTopic("/demo/sine_1")).toBe(true);
    expect(typingTopic("")).toBe(true);
  });

  it("should stop holding once a field or index is typed", () => {
    expect(typingTopic("/demo.data")).toBe(false);
    expect(typingTopic("/demo[0]")).toBe(false);
  });
});

describe("unusable", () => {
  it("should refuse text where a number is wanted, saying why", () => {
    expect(unusable("text", "string", "number")).toBe("string: needs a number");
  });

  it("should refuse an array of text where a number is wanted", () => {
    expect(unusable("array", "string[]", "number")).toBe(
      "string[]: needs a number",
    );
  });

  it("should take an array of numbers where a number is wanted, as one is picked from it", () => {
    expect(unusable("array", "float64[]", "number")).toBeNull();
  });

  it("should take text where any value will do", () => {
    expect(unusable("text", "string", "value")).toBeNull();
    expect(unusable("text", "string", "any")).toBeNull();
  });
});

describe("rowsOf, while a topic is typed", () => {
  const topics = check("/de", [
    ["/demo/sine", "std_msgs/Float64"],
    ["/demo/pose", "geometry_msgs/Pose"],
  ]);

  it("should offer each topic as a topic, by name", () => {
    expect(rowsOf("/de", topics, "any")).toEqual([
      {
        label: "/demo/sine",
        detail: "std_msgs/Float64",
        next: "/demo/sine",
        reach: "topic",
        usable: true,
      },
      {
        label: "/demo/pose",
        detail: "geometry_msgs/Pose",
        next: "/demo/pose",
        reach: "topic",
        usable: true,
      },
    ]);
  });

  it("should offer a topic holding one number as the whole path to it", () => {
    const leads = new Map([
      ["/demo/sine", { text: "data", detail: "float64" }],
    ]);

    expect(rowsOf("/de", topics, "number", leads)[0]).toEqual({
      label: "/demo/sine.data",
      detail: "float64",
      next: "/demo/sine.data",
      reach: "number",
      usable: true,
    });
  });

  it("should offer a topic whole where anything will do, though it holds one field", () => {
    const leads = new Map([
      ["/demo/sine", { text: "data", detail: "float64" }],
    ]);

    expect(rowsOf("/de", topics, "any", leads)[0]?.next).toBe("/demo/sine");
  });

  it("should offer a topic as a topic when its one field is a message", () => {
    const leads = new Map([
      ["/demo/sine", { text: "pose", detail: "geometry_msgs/Pose" }],
    ]);

    expect(rowsOf("/de", topics, "number", leads)[0]).toMatchObject({
      next: "/demo/sine",
      reach: "topic",
    });
  });

  it("should grey a topic holding only text where a number is wanted, and put it last", () => {
    const leads = new Map<string, Choice | null>([
      ["/demo/sine", { text: "data", detail: "string" }],
      ["/demo/pose", null],
    ]);

    const rows = rowsOf("/de", topics, "number", leads);

    expect(rows.map((r) => r.label)).toEqual(["/demo/pose", "/demo/sine.data"]);
    expect(rows[1]).toMatchObject({
      usable: false,
      detail: "string: needs a number",
    });
  });
});

describe("rowsOf, for fields", () => {
  it("should put each field in place of the text it replaces", () => {
    const fields = check("/pose.po", [["position", "geometry_msgs/Point"]], {
      replace: [6, 8],
    });

    expect(rowsOf("/pose.po", fields, "number")[0]).toMatchObject({
      label: "position",
      next: "/pose.position",
      reach: "message",
    });
  });

  it("should keep the text after what is replaced", () => {
    const fields = check("/a.x.y", [["b", "float64"]], { replace: [3, 4] });

    expect(rowsOf("/a.x.y", fields, "number")[0]?.next).toBe("/a.b.y");
  });

  it("should grey text where a number is wanted, say why, and list it after the usable", () => {
    const fields = check("/s.", [
      ["name", "string"],
      ["value", "float64"],
    ]);

    const rows = rowsOf("/s.", fields, "number");

    expect(rows.map((r) => [r.label, r.usable, r.detail])).toEqual([
      ["value", true, "float64"],
      ["name", false, "string: needs a number"],
    ]);
  });

  it("should offer text where any value will do", () => {
    const fields = check("/s.", [["name", "string"]]);

    expect(rowsOf("/s.", fields, "value")[0]).toMatchObject({
      reach: "text",
      usable: true,
      detail: "string",
    });
  });

  it("should offer functions after .@ as they are, whatever their detail", () => {
    const fields = check("/s.data.@", [["derivative", "string"]], {
      replace: [9, 9],
    });

    expect(rowsOf("/s.data.@", fields, "number")[0]).toMatchObject({
      next: "/s.data.@derivative",
      reach: "other",
      usable: true,
    });
  });
});

describe("choiceRows", () => {
  const frames: Choice[] = [
    { text: "base_link", detail: "" },
    { text: "map", detail: "root" },
    { text: "/odom_link", detail: "" },
    { text: "link_camera", detail: "" },
  ];

  it("should keep the choices containing the text, those starting with it first", () => {
    expect(choiceRows(frames, "link").map((r) => r.label)).toEqual([
      "link_camera",
      "base_link",
      "/odom_link",
    ]);
  });

  it("should match a choice's start whether or not a slash is typed", () => {
    expect(choiceRows(frames, "odom")[0]?.label).toBe("/odom_link");
    expect(choiceRows(frames, "/MAP")[0]?.label).toBe("map");
  });

  it("should list every choice, usable, while nothing is typed", () => {
    const rows = choiceRows(frames, " ");

    expect(rows).toHaveLength(4);
    expect(rows.every((r) => r.usable && r.next === r.label)).toBe(true);
  });

  it("should list at most a hundred", () => {
    const many = Array.from({ length: 150 }, (_, i) => ({
      text: `/t${i}`,
      detail: "",
    }));

    expect(choiceRows(many, "")).toHaveLength(100);
  });
});

describe("highlightedRow", () => {
  const rows = [
    row({ usable: false }),
    row({ usable: true }),
    row({ usable: true }),
  ];

  it("should highlight the first row that can be used", () => {
    expect(highlightedRow(rows, null, "/a")).toBe(1);
  });

  it("should keep the row the arrows moved to while the text is the same", () => {
    expect(highlightedRow(rows, { text: "/a", at: 2 }, "/a")).toBe(2);
  });

  it("should go back to the first usable row once the text changes", () => {
    expect(highlightedRow(rows, { text: "/a", at: 2 }, "/ab")).toBe(1);
  });

  it("should not keep a row that can no longer be used", () => {
    expect(highlightedRow(rows, { text: "/a", at: 0 }, "/a")).toBe(1);
  });

  it("should highlight none when none can be used", () => {
    expect(highlightedRow([row({ usable: false })], null, "")).toBe(-1);
  });
});

describe("taking", () => {
  const topic = row({ reach: "topic", next: "/odom" });

  it("should go on from a topic into its fields, by Enter or Tab", () => {
    expect(taking(topic, "number", true)).toEqual({
      text: "/odom.",
      done: false,
    });
    expect(taking(topic, "value", false)).toEqual({
      text: "/odom.",
      done: false,
    });
  });

  it("should keep a topic on Enter where anything will do, and go into it on Tab", () => {
    expect(taking(topic, "any", true)).toEqual({ text: "/odom", done: true });
    expect(taking(topic, "any", false)).toEqual({
      text: "/odom.",
      done: false,
    });
  });

  it("should keep a topic where a topic is wanted, on Enter only", () => {
    expect(taking(topic, "topic", true)).toEqual({
      text: "/odom",
      done: true,
    });
    expect(taking(topic, "topic", false)).toEqual({
      text: "/odom",
      done: false,
    });
  });

  it("should go on from a message into its fields unless anything will do", () => {
    const message = row({ reach: "message", next: "/odom.pose" });

    expect(taking(message, "number", true).text).toBe("/odom.pose.");
    expect(taking(message, "any", true)).toEqual({
      text: "/odom.pose",
      done: true,
    });
  });

  it("should pick the first of an array unless anything will do", () => {
    const array = row({ reach: "array", next: "/scan.ranges" });

    expect(taking(array, "number", true)).toEqual({
      text: "/scan.ranges[0]",
      done: false,
    });
    expect(taking(array, "any", true).done).toBe(true);
  });

  it("should keep a number on Enter and only complete it on Tab", () => {
    const number = row({ reach: "number", next: "/s.data" });

    expect(taking(number, "number", true)).toEqual({
      text: "/s.data",
      done: true,
    });
    expect(taking(number, "number", false).done).toBe(false);
  });

  it("should keep text on Enter only where something other than a number is wanted", () => {
    const text = row({ reach: "text", next: "/s.name" });

    expect(taking(text, "value", true).done).toBe(true);
    expect(taking(text, "number", true).done).toBe(false);
  });

  it("should keep another choice on Enter only where a topic is wanted", () => {
    const other = row({ reach: "other", next: "base_link" });

    expect(taking(other, "topic", true).done).toBe(true);
    expect(taking(other, "number", true)).toEqual({
      text: "base_link",
      done: false,
    });
  });
});

describe("nextUsable", () => {
  const rows = [
    row({ usable: true }),
    row({ usable: false }),
    row({ usable: true }),
  ];

  it("should pass over rows that cannot be used", () => {
    expect(nextUsable(rows, 0, 1)).toBe(2);
    expect(nextUsable(rows, 2, -1)).toBe(0);
  });

  it("should go round at either end", () => {
    expect(nextUsable(rows, 2, 1)).toBe(0);
    expect(nextUsable(rows, 0, -1)).toBe(2);
  });

  it("should find none among no rows or none usable", () => {
    expect(nextUsable([], 0, 1)).toBe(-1);
    expect(nextUsable([row({ usable: false })], 0, 1)).toBe(-1);
  });
});

describe("fits", () => {
  const problem = { message: "a plot needs a number", start: 0, end: 3 };

  it("should keep nothing that was not checked", () => {
    expect(fits(null, "any")).toBe(false);
  });

  it("should keep a number's path only once it has no problem", () => {
    expect(fits(check("", [], { typeName: "float64" }), "number")).toBe(true);
    expect(fits(check("", [], { typeName: "string", problem }), "number")).toBe(
      false,
    );
  });

  it("should keep any value's path but not a whole message's", () => {
    expect(fits(check("", [], { typeName: "string", problem }), "value")).toBe(
      true,
    );
    expect(
      fits(check("", [], { typeName: "geometry_msgs/Pose", problem }), "value"),
    ).toBe(false);
  });

  it("should keep any path that reaches a type where anything will do", () => {
    expect(
      fits(check("", [], { typeName: "geometry_msgs/Pose", problem }), "any"),
    ).toBe(true);
    expect(fits(check("", [], { problem }), "any")).toBe(false);
  });
});

describe("problemFor", () => {
  const problem = { message: "a plot needs a number", start: 0, end: 5 };

  it("should show no problem where Rust found none", () => {
    expect(problemFor(check("", []), "number")).toBeNull();
    expect(problemFor(null, "number")).toBeNull();
  });

  it("should show Rust's problem as it is where a number is wanted", () => {
    expect(
      problemFor(check("", [], { typeName: "string", problem }), "number"),
    ).toBe(problem);
  });

  it("should not show Plot's own problem where any value will do", () => {
    expect(
      problemFor(check("", [], { typeName: "string", problem }), "value"),
    ).toBeNull();
  });

  it("should ask for one of a message's fields where a value is wanted", () => {
    expect(
      problemFor(
        check("", [], { typeName: "geometry_msgs/Pose", problem }),
        "value",
      ),
    ).toEqual({
      ...problem,
      message:
        "This reaches a whole `geometry_msgs/Pose`; pick one of its fields",
    });
  });

  it("should show a path that reaches nothing as wrong, whatever is wanted", () => {
    const wrong = { message: "no field `x`", start: 3, end: 4 };

    expect(problemFor(check("", [], { problem: wrong }), "any")).toBe(wrong);
  });
});

describe("fieldsOf", () => {
  it("should ask for a path's fields once, by its schema", async () => {
    const schema = freshSchema();
    const ask = asking({ "/odom": [["pose", "geometry_msgs/Pose"]] });

    await fieldsOf(ask, "/odom", schema);
    const fields = await fieldsOf(ask, "/odom", schema);

    expect(fields).toEqual([{ text: "pose", detail: "geometry_msgs/Pose" }]);
    expect(ask).toHaveBeenCalledTimes(1);
    expect(ask).toHaveBeenCalledWith("/odom.");
  });

  it("should ask again where none were found yet", async () => {
    const schema = freshSchema();
    const ask = asking({});

    await fieldsOf(ask, "/late", schema);
    await fieldsOf(ask, "/late", schema);

    expect(ask).toHaveBeenCalledTimes(2);
  });

  it("should find none, and ask again, when the question fails", async () => {
    const schema = freshSchema();
    const ask = vi.fn<PathAsk>(() => Promise.reject(new Error("gone")));

    expect(await fieldsOf(ask, "/x", schema)).toEqual([]);
    await fieldsOf(ask, "/x", schema);

    expect(ask).toHaveBeenCalledTimes(2);
  });
});

describe("leadOf", () => {
  it("should give a topic's field when it holds just one", async () => {
    const ask = asking({ "/sine": [["data", "float64"]] });

    expect(await leadOf(ask, "/sine", freshSchema())).toEqual({
      text: "data",
      detail: "float64",
    });
  });

  it("should give none for a topic of several fields", async () => {
    const ask = asking({
      "/p": [
        ["x", "float64"],
        ["y", "float64"],
      ],
    });

    expect(await leadOf(ask, "/p", freshSchema())).toBeNull();
  });
});

describe("firstSteps", () => {
  const topic = (name: string) => ({ name, schemaName: freshSchema() });

  it("should offer topics themselves where anything will do", async () => {
    const topics = ["/a", "/b", "/c"].map(topic);

    expect(await firstSteps(asking({}), topics, "any", 2)).toEqual([
      "/a",
      "/b",
    ]);
  });

  it("should offer topics themselves when no path can be checked", async () => {
    expect(await firstSteps(null, [topic("/a")], "number")).toEqual(["/a"]);
  });

  it("should offer topics holding one number first", async () => {
    const ask = asking({
      "/pose": [
        ["x", "float64"],
        ["y", "float64"],
      ],
      "/sine": [["data", "float64"]],
    });

    expect(
      await firstSteps(ask, [topic("/pose"), topic("/sine")], "number"),
    ).toEqual(["/sine.data", "/pose.x"]);
  });

  it("should pass over when and where a message was made", async () => {
    const ask = asking({
      "/imu": [
        ["header", "std_msgs/Header"],
        ["stamp", "float64"],
        ["accel", "float64"],
      ],
      "/imu.header": [["seq", "uint32"]],
    });

    expect(await firstSteps(ask, [topic("/imu")], "number")).toEqual([
      "/imu.accel",
    ]);
  });

  it("should go into messages for their first measurement", async () => {
    const ask = asking({
      "/odom": [
        ["child_frame_id", "string"],
        ["pose", "geometry_msgs/PoseWithCovariance"],
      ],
      "/odom.pose": [["pose", "geometry_msgs/Pose"]],
      "/odom.pose.pose": [["position", "geometry_msgs/Point"]],
      "/odom.pose.pose.position": [["x", "float64"]],
    });

    expect(await firstSteps(ask, [topic("/odom")], "number")).toEqual([
      "/odom.pose.pose.position.x",
    ]);
  });

  it("should look no more than three levels into a message", async () => {
    const ask = asking({
      "/deep": [
        ["a", "m/A"],
        ["z", "string"],
      ],
      "/deep.a": [["b", "m/B"]],
      "/deep.a.b": [["c", "m/C"]],
      "/deep.a.b.c": [["d", "m/D"]],
      "/deep.a.b.c.d": [["x", "float64"]],
    });

    expect(await firstSteps(ask, [topic("/deep")], "number")).toEqual([]);
  });

  it("should take a count only from a topic that holds nothing else", async () => {
    const ask = asking({
      "/count": [["data", "int32"]],
      "/mixed": [
        ["n", "int32"],
        ["v", "float32"],
      ],
    });

    expect(
      await firstSteps(ask, [topic("/mixed"), topic("/count")], "number"),
    ).toEqual(["/count.data", "/mixed.v"]);
  });

  it("should take text where a value is wanted, from a topic that holds only it", async () => {
    const ask = asking({
      "/mode": [["data", "string"]],
      "/state": [
        ["name", "string"],
        ["code", "uint8"],
      ],
    });

    expect(
      await firstSteps(ask, [topic("/state"), topic("/mode")], "value"),
    ).toEqual(["/mode.data"]);
  });

  it("should offer no more than asked for", async () => {
    const tree: Record<string, [string, string][]> = {};
    const topics = Array.from({ length: 8 }, (_, i) => {
      tree[`/t${i}`] = [["data", "float64"]];
      return topic(`/t${i}`);
    });

    expect(await firstSteps(asking(tree), topics, "number", 3)).toHaveLength(3);
  });

  it("should not ask again about a topic with no fields known", async () => {
    const ask = asking({ "/b": [["data", "float64"]] });

    await firstSteps(ask, [topic("/a"), topic("/b")], "number");

    expect(ask.mock.calls.filter(([text]) => text === "/a.")).toHaveLength(1);
  });

  it("should leave out topics with no fields known", async () => {
    const ask = asking({ "/b": [["data", "float64"]] });

    expect(await firstSteps(ask, [topic("/a"), topic("/b")], "number")).toEqual(
      ["/b.data"],
    );
  });
});
