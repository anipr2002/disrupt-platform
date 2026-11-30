import { describe, expect, it } from "vitest";
import {
  type Dropped,
  firstAndMore,
  numberPath,
  pathOrTopic,
  schemaIn,
  setsTopic,
  text,
} from "./describe";

const drop = (change: Partial<Dropped> = {}): Dropped => ({
  topic: "/odom",
  schema: "nav_msgs/msg/Odometry",
  ...change,
});

describe("text", () => {
  it("should give a setting's text trimmed", () => {
    expect(text("  /odom ")).toBe("/odom");
  });

  it("should give none for empty text or what is not text", () => {
    expect(text("   ")).toBeNull();
    expect(text(3)).toBeNull();
    expect(text(undefined)).toBeNull();
  });
});

describe("firstAndMore", () => {
  it("should give one value alone", () => {
    expect(firstAndMore(["/a"])).toBe("/a");
  });

  it("should give the first value and how many more", () => {
    expect(firstAndMore(["/a", "/b", "/c"])).toBe("/a +2");
  });

  it("should give none for no values", () => {
    expect(firstAndMore([])).toBeNull();
  });
});

describe("numberPath", () => {
  it("should take the path dragged", () => {
    expect(numberPath(drop({ path: "/odom.pose.pose.position.x" }))).toBe(
      "/odom.pose.pose.position.x",
    );
  });

  it("should refuse a path known not to reach a number", () => {
    expect(
      numberPath(drop({ path: "/odom.header.frame_id", numeric: false })),
    ).toBeNull();
  });

  it("should take the data of a whole message holding one number", () => {
    expect(
      numberPath(drop({ topic: "/v", schema: "std_msgs/msg/Float64" })),
    ).toBe("/v.data");
    expect(numberPath(drop({ topic: "/n", schema: "std_msgs/Int32" }))).toBe(
      "/n.data",
    );
    expect(
      numberPath(drop({ topic: "/b", schema: "example_interfaces/msg/Bool" })),
    ).toBe("/b.data");
  });

  it("should refuse a whole message of any other kind", () => {
    expect(numberPath(drop())).toBeNull();
    expect(numberPath(drop({ schema: "std_msgs/msg/String" }))).toBeNull();
    expect(
      numberPath(drop({ schema: "std_msgs/msg/Float64MultiArray" })),
    ).toBeNull();
  });
});

describe("pathOrTopic", () => {
  it("should give the path dragged, or the topic when none was", () => {
    expect(pathOrTopic(drop({ path: "/odom.twist" }))).toBe("/odom.twist");
    expect(pathOrTopic(drop())).toBe("/odom");
  });
});

describe("schemaIn", () => {
  it("should match a schema however the source writes its package", () => {
    const wanted = ["geometry_msgs/msg/Twist"];

    expect(schemaIn("geometry_msgs/Twist", wanted)).toBe(true);
    expect(schemaIn("geometry_msgs::msg::Twist", wanted)).toBe(true);
    expect(schemaIn("geometry_msgs/msg/Twist", ["geometry_msgs/Twist"])).toBe(
      true,
    );
  });

  it("should not match another schema", () => {
    expect(
      schemaIn("geometry_msgs/msg/TwistStamped", ["geometry_msgs/Twist"]),
    ).toBe(false);
  });
});

describe("setsTopic", () => {
  const take = setsTopic<{ topic: string; other: number }>("topic", [
    "geometry_msgs/Twist",
  ]);

  it("should set the key to a topic of a schema it takes, keeping the rest", () => {
    expect(
      take(
        { topic: "", other: 1 },
        drop({ topic: "/cmd_vel", schema: "geometry_msgs/msg/Twist" }),
      ),
    ).toEqual({ topic: "/cmd_vel", other: 1 });
  });

  it("should refuse a topic of another schema", () => {
    expect(take({ topic: "", other: 1 }, drop())).toBeNull();
  });

  it("should refuse a path into a message", () => {
    expect(
      take(
        { topic: "", other: 1 },
        drop({ schema: "geometry_msgs/Twist", path: "/odom.linear" }),
      ),
    ).toBeNull();
  });

  it("should take a topic of any schema when given none", () => {
    expect(
      setsTopic<{ topic: string }>("topic")({ topic: "" }, drop()),
    ).toEqual({ topic: "/odom" });
  });
});
