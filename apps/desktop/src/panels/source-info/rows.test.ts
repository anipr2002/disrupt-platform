import { describe, expect, it } from "vitest";
import { checkDefinition } from "../check-definition";
import type { Topic } from "../context";
import sourceInfo from ".";
import { countWords, rowsOf } from "./rows";

const topic = (name: string, schemaName: string, encoding = "cdr"): Topic => ({
  name,
  schemaName,
  encoding,
  schemaEncoding: encoding === "cdr" ? "ros2msg" : "",
});

describe("the Data Source Info panel's definition", () => {
  it("should be sound, under Foxglove's type, with no settings", () => {
    checkDefinition(sourceInfo);
    expect(sourceInfo.type).toBe("SourceInfo");
    expect(sourceInfo.settings({})).toEqual([]);
  });
});

describe("rowsOf", () => {
  it("should list topics by name with their schema and encodings", () => {
    expect(
      rowsOf([
        topic("/odom", "nav_msgs/msg/Odometry"),
        topic("/clock", "rosgraph_msgs/msg/Clock"),
      ]),
    ).toEqual([
      {
        topic: "/clock",
        schema: "rosgraph_msgs/msg/Clock",
        encoding: "cdr · ros2msg",
      },
      {
        topic: "/odom",
        schema: "nav_msgs/msg/Odometry",
        encoding: "cdr · ros2msg",
      },
    ]);
  });

  it("should list a topic named twice once", () => {
    expect(rowsOf([topic("/a", "x/A"), topic("/a", "x/A")]).length).toBe(1);
  });

  it("should leave out an encoding the source does not say", () => {
    expect(rowsOf([topic("/a", "x/A", "json")])[0]?.encoding).toBe("json");
  });
});

describe("countWords", () => {
  it("should count topics and schemas, one and many", () => {
    expect(countWords(rowsOf([topic("/a", "x/A")]))).toBe("1 topic, 1 schema");
    expect(countWords(rowsOf([topic("/a", "x/A"), topic("/b", "x/A")]))).toBe(
      "2 topics, 1 schema",
    );
    expect(countWords([])).toBe("0 topics, 0 schemas");
  });
});
