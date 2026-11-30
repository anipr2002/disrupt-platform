import { describe, expect, it } from "vitest";
import {
  type FieldSuggestion,
  type FieldsOf,
  serviceRequestOf,
  templateOf,
} from "./template";

/** A source whose path check answers from `definitions`, by the path asked. */
const source = (definitions: Record<string, [string, string][]>) => {
  const asked: string[] = [];
  const fieldsOf: FieldsOf = async (path) => {
    asked.push(path);
    return (definitions[path] ?? []).map(
      ([text, detail]): FieldSuggestion => ({ text, detail }),
    );
  };
  return { fieldsOf, asked };
};

describe("templateOf", () => {
  it("should give every primitive field its zero", async () => {
    const { fieldsOf } = source({
      "/t.": [
        ["count", "uint32"],
        ["speed", "float64"],
        ["on", "bool"],
        ["name", "string"],
        ["stamp", "time"],
        ["wait", "duration"],
      ],
    });

    expect(await templateOf("/t", fieldsOf)).toEqual({
      count: 0,
      speed: 0,
      on: false,
      name: "",
      stamp: { sec: 0, nsec: 0 },
      wait: { sec: 0, nsec: 0 },
    });
  });

  it("should fill a nested message from its own fields", async () => {
    const { fieldsOf } = source({
      "/goal.": [["header", "std_msgs/Header"]],
      "/goal.header.": [["frame_id", "string"]],
    });

    expect(await templateOf("/goal", fieldsOf)).toEqual({
      header: { frame_id: "" },
    });
  });

  it("should leave a variable array empty", async () => {
    const { fieldsOf } = source({ "/t.": [["data", "uint8[]"]] });

    expect(await templateOf("/t", fieldsOf)).toEqual({ data: [] });
  });

  it("should fill a fixed array of primitives with zeros", async () => {
    const { fieldsOf } = source({ "/t.": [["covariance", "float64[3]"]] });

    expect(await templateOf("/t", fieldsOf)).toEqual({ covariance: [0, 0, 0] });
  });

  it("should fill a fixed array of messages with copies of one element's template", async () => {
    const { fieldsOf, asked } = source({
      "/t.": [["corners", "geometry_msgs/Point[2]"]],
      "/t.corners[0].": [["x", "float64"]],
    });

    const template = await templateOf("/t", fieldsOf);

    expect(template).toEqual({ corners: [{ x: 0 }, { x: 0 }] });
    expect(asked).toEqual(["/t.", "/t.corners[0]."]);
    const corners = template?.corners as object[];
    expect(corners[0]).not.toBe(corners[1]);
  });

  it("should turn a quaternion of zeros into the identity", async () => {
    const { fieldsOf } = source({
      "/t.": [["orientation", "geometry_msgs/Quaternion"]],
      "/t.orientation.": [
        ["x", "float64"],
        ["y", "float64"],
        ["z", "float64"],
        ["w", "float64"],
      ],
    });

    expect(await templateOf("/t", fieldsOf)).toEqual({
      orientation: { x: 0, y: 0, z: 0, w: 1 },
    });
  });

  it("should write a quoted field name bare, asking for it as quoted", async () => {
    const { fieldsOf, asked } = source({
      "/t.": [['"my field"', "pkg/Inner"]],
      '/t."my field".': [["v", "int8"]],
    });

    expect(await templateOf("/t", fieldsOf)).toEqual({ "my field": { v: 0 } });
    expect(asked).toContain('/t."my field".');
  });

  it("should give none for a topic the source has no definition of", async () => {
    const { fieldsOf } = source({});

    expect(await templateOf("/unknown", fieldsOf)).toBeNull();
  });

  it("should leave a nested message with no fields as an empty object", async () => {
    const { fieldsOf } = source({ "/t.": [["empty", "std_msgs/Empty"]] });

    expect(await templateOf("/t", fieldsOf)).toEqual({ empty: {} });
  });

  it("should stop going deeper than eight messages down", async () => {
    // A definition that nests itself without end, as a broken source might give.
    const fieldsOf: FieldsOf = async () => [
      { text: "next", detail: "pkg/Loop" },
    ];

    const template = await templateOf("/t", fieldsOf);

    let depth = 0;
    let node = template as Record<string, unknown>;
    while (node && Object.keys(node).length > 0) {
      node = node.next as Record<string, unknown>;
      depth += 1;
    }
    expect(depth).toBe(9);
  });

  it("should ask at most 64 questions of one definition", async () => {
    let asked = 0;
    // Each message holds eight more, so a full walk would ask thousands.
    const fieldsOf: FieldsOf = async () => {
      asked += 1;
      return Array.from({ length: 8 }, (_, i) => ({
        text: `m${i}`,
        detail: "pkg/Wide",
      }));
    };

    await templateOf("/t", fieldsOf);

    expect(asked).toBe(64);
  });
});

describe("serviceRequestOf", () => {
  it("should give the request of a common service, with or without /srv/", () => {
    expect(serviceRequestOf("std_srvs/srv/SetBool")).toEqual({ data: false });
    expect(serviceRequestOf("std_srvs/SetBool")).toEqual({ data: false });
  });

  it("should give none for a service type it does not know, or none given", () => {
    expect(serviceRequestOf("my_pkg/srv/DoThing")).toBeNull();
    expect(serviceRequestOf(undefined)).toBeNull();
  });

  it("should give a copy each time, so editing one leaves the next alone", () => {
    const first = serviceRequestOf("rcl_interfaces/srv/GetParameters") as {
      names: string[];
    };
    first.names.push("speed");

    expect(serviceRequestOf("rcl_interfaces/srv/GetParameters")).toEqual({
      names: [],
    });
  });
});
