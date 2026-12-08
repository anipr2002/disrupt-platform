import { describe, expect, it } from "vitest";
import { DEFAULT_CONFIG as DEFAULT_3D } from "./3d/config";
import type { Dropped } from "./describe";
import {
  audioHooks,
  callServiceHooks,
  diagnosticStatusHooks,
  diagnosticSummaryHooks,
  gaugeHooks,
  imageHooks,
  mapHooks,
  panelTypeFor,
  plotHooks,
  publishHooks,
  rawMessagesHooks,
  rosOutHooks,
  sliderHooks,
  stateTransitionsHooks,
  teleopHooks,
  threeDHooks,
} from "./hooks";
import { DEFAULT_IMAGE } from "./image/image";
import { DEFAULT_PLOT, NEW_PATH } from "./plot/config";

// Each hook takes its panel's config; the tests give only the fields it reads.
// biome-ignore lint/suspicious/noExplicitAny: configs built partially for the hook under test
const cfg = (value: Record<string, unknown>): any => value;

const topic = (name: string, schema: string): Dropped => ({
  topic: name,
  schema,
});
const path = (value: string, numeric?: boolean): Dropped => ({
  topic: value.split(".")[0] ?? value,
  schema: "nav_msgs/msg/Odometry",
  path: value,
  numeric,
});

const describeOf = <C>(
  hooks: { describe?: (config: C) => string | null },
  config: C,
) => hooks.describe?.(config);
const dropOn = <C>(
  hooks: { acceptDrop?: (config: C, dropped: Dropped) => C | null },
  config: C,
  dropped: Dropped,
) => hooks.acceptDrop?.(config, dropped);

describe("Plot", () => {
  it("should be titled by its title when it has one", () => {
    expect(describeOf(plotHooks, { ...DEFAULT_PLOT, title: " Speeds " })).toBe(
      "Speeds",
    );
  });

  it("should be titled by its first shown series and how many more, by label or path", () => {
    const config = {
      ...DEFAULT_PLOT,
      paths: [
        { ...NEW_PATH, value: "/a.x", enabled: false },
        { ...NEW_PATH, value: "/b.x", label: "Left wheel" },
        { ...NEW_PATH, value: "/c.x" },
        { ...NEW_PATH, value: " " },
      ],
    };

    expect(describeOf(plotHooks, config)).toBe("Left wheel +1");
  });

  it("should be untitled with no series", () => {
    expect(describeOf(plotHooks, DEFAULT_PLOT)).toBeNull();
  });

  it("should add a dropped number path as a new series", () => {
    const next = dropOn(plotHooks, DEFAULT_PLOT, path("/odom.twist.linear.x"));

    expect(next?.paths).toEqual([
      { ...NEW_PATH, value: "/odom.twist.linear.x" },
    ]);
  });

  it("should add a whole message of one number as its data", () => {
    const next = dropOn(
      plotHooks,
      DEFAULT_PLOT,
      topic("/battery", "std_msgs/msg/Float32"),
    );

    expect(next?.paths.map((p) => p.value)).toEqual(["/battery.data"]);
  });

  it("should refuse a series it already has", () => {
    const config = { ...DEFAULT_PLOT, paths: [{ ...NEW_PATH, value: "/a.x" }] };

    expect(dropOn(plotHooks, config, path("/a.x"))).toBeNull();
  });

  it("should refuse what reaches no number", () => {
    expect(dropOn(plotHooks, DEFAULT_PLOT, path("/a.name", false))).toBeNull();
    expect(
      dropOn(plotHooks, DEFAULT_PLOT, topic("/odom", "nav_msgs/msg/Odometry")),
    ).toBeNull();
  });
});

describe("State Transitions", () => {
  const empty = cfg({ paths: [] });

  it("should take a whole text message as its data", () => {
    const next = dropOn(
      stateTransitionsHooks,
      empty,
      topic("/mode", "std_msgs/msg/String"),
    );

    expect(next?.paths).toEqual([
      { value: "/mode.data", enabled: true, timestampMethod: "receiveTime" },
    ]);
  });

  it("should take a path to text, which Plot would refuse", () => {
    const next = dropOn(stateTransitionsHooks, empty, path("/a.state", false));

    expect(next?.paths.map((p: { value: string }) => p.value)).toEqual([
      "/a.state",
    ]);
  });

  it("should refuse a whole message of any other kind", () => {
    expect(
      dropOn(stateTransitionsHooks, empty, topic("/odom", "nav_msgs/Odometry")),
    ).toBeNull();
  });

  it("should be titled by its first series and how many more", () => {
    const config = cfg({
      paths: [{ value: "/a.state" }, { value: "/b.state" }],
    });

    expect(describeOf(stateTransitionsHooks, config)).toBe("/a.state +1");
  });
});

describe("Gauge and Indicator", () => {
  it("should be titled by the path read", () => {
    expect(describeOf(gaugeHooks, cfg({ path: "/battery.data" }))).toBe(
      "/battery.data",
    );
  });

  it("should read the number path dropped, in place of the one it had", () => {
    expect(
      dropOn(gaugeHooks, cfg({ path: "/old", max: 5 }), path("/a.x")),
    ).toEqual({ path: "/a.x", max: 5 });
  });

  it("should refuse what reaches no number", () => {
    expect(
      dropOn(gaugeHooks, cfg({ path: "" }), path("/a.s", false)),
    ).toBeNull();
  });
});

describe("Raw Messages and Table", () => {
  it("should show the path dropped, or the whole topic", () => {
    expect(
      dropOn(rawMessagesHooks, cfg({ topicPath: "" }), path("/odom.pose")),
    ).toEqual({ topicPath: "/odom.pose" });
    expect(
      dropOn(rawMessagesHooks, cfg({ topicPath: "/x" }), topic("/odom", "a/B")),
    ).toEqual({ topicPath: "/odom" });
  });

  it("should be titled by what it shows", () => {
    expect(describeOf(rawMessagesHooks, cfg({ topicPath: "/odom" }))).toBe(
      "/odom",
    );
  });
});

describe("Audio", () => {
  it("should be titled by its topic", () => {
    expect(describeOf(audioHooks, cfg({ topic: "/mic" }))).toBe("/mic");
    expect(describeOf(audioHooks, cfg({}))).toBeNull();
  });

  it("should take a topic of raw or compressed audio dropped on it, and nothing else", () => {
    expect(
      dropOn(audioHooks, cfg({}), topic("/mic", "foxglove.RawAudio"))?.topic,
    ).toBe("/mic");
    expect(
      dropOn(
        audioHooks,
        cfg({}),
        topic("/voice", "foxglove_msgs/msg/CompressedAudio"),
      )?.topic,
    ).toBe("/voice");
    expect(
      dropOn(audioHooks, cfg({}), topic("/camera", "sensor_msgs/msg/Image")),
    ).toBeNull();
  });
});

describe("Image", () => {
  it("should show a dropped topic of pictures, in place of the older setting", () => {
    const next = dropOn(
      imageHooks,
      { ...DEFAULT_IMAGE, cameraTopic: "/old" },
      topic("/camera/image", "sensor_msgs/msg/Image"),
    );

    expect(next?.imageMode.imageTopic).toBe("/camera/image");
    expect(next?.cameraTopic).toBeUndefined();
  });

  it("should show compressed video too", () => {
    const next = dropOn(
      imageHooks,
      DEFAULT_IMAGE,
      topic("/video", "foxglove.CompressedVideo"),
    );

    expect(next?.imageMode.imageTopic).toBe("/video");
  });

  it("should refuse what is not a picture, and paths into one", () => {
    expect(
      dropOn(imageHooks, DEFAULT_IMAGE, topic("/odom", "nav_msgs/Odometry")),
    ).toBeNull();
    expect(
      dropOn(imageHooks, DEFAULT_IMAGE, {
        ...topic("/camera", "sensor_msgs/msg/Image"),
        path: "/camera.width",
      }),
    ).toBeNull();
  });

  it("should be titled by its topic, or untitled with none", () => {
    expect(describeOf(imageHooks, { imageMode: { imageTopic: "/cam" } })).toBe(
      "/cam",
    );
    expect(describeOf(imageHooks, DEFAULT_IMAGE)).toBeNull();
  });
});

describe("3D", () => {
  it("should list a dropped topic it draws, shown", () => {
    const next = dropOn(
      threeDHooks,
      DEFAULT_3D,
      topic("/scan", "sensor_msgs/msg/LaserScan"),
    );

    expect(next?.topics["/scan"]).toEqual({ visible: true });
  });

  it("should show again a topic listed but hidden, keeping its settings", () => {
    const config = {
      ...DEFAULT_3D,
      topics: { "/scan": { visible: false, pointSize: 4 } },
    };

    const next = dropOn(
      threeDHooks,
      config,
      topic("/scan", "sensor_msgs/LaserScan"),
    );

    expect(next?.topics["/scan"]).toEqual({ visible: true, pointSize: 4 });
  });

  it("should take transforms without listing them, as it reads them by itself", () => {
    const next = dropOn(
      threeDHooks,
      DEFAULT_3D,
      topic("/tf", "tf2_msgs/msg/TFMessage"),
    );

    expect(next).toBe(DEFAULT_3D);
  });

  it("should refuse what it does not draw, and paths", () => {
    expect(
      dropOn(threeDHooks, DEFAULT_3D, topic("/odom", "nav_msgs/Odometry")),
    ).toBeNull();
    expect(
      dropOn(threeDHooks, DEFAULT_3D, {
        ...topic("/scan", "sensor_msgs/LaserScan"),
        path: "/scan.ranges",
      }),
    ).toBeNull();
  });

  it("should be titled by its shown topics, sorted, first and how many more", () => {
    const config = {
      ...DEFAULT_3D,
      topics: {
        "/z": { visible: true },
        "/a": {},
        "/hidden": { visible: false },
      },
    };

    expect(describeOf(threeDHooks, config)).toBe("/a +1");
  });
});

describe("Map", () => {
  const map = cfg({ followTopic: "", disabledTopics: ["/gps", "/other"] });

  it("should draw a dropped fix topic again and follow it when it follows none", () => {
    const next = dropOn(
      mapHooks,
      map,
      topic("/gps", "sensor_msgs/msg/NavSatFix"),
    );

    expect(next).toEqual({ followTopic: "/gps", disabledTopics: ["/other"] });
  });

  it("should keep following the topic it follows", () => {
    const next = dropOn(
      mapHooks,
      cfg({ followTopic: "/first", disabledTopics: [] }),
      topic("/gps", "foxglove.LocationFix"),
    );

    expect(next?.followTopic).toBe("/first");
  });

  it("should refuse what it does not draw", () => {
    expect(
      dropOn(mapHooks, map, topic("/odom", "nav_msgs/Odometry")),
    ).toBeNull();
  });

  it("should refuse a path into a fix", () => {
    const into = {
      ...topic("/gps", "sensor_msgs/msg/NavSatFix"),
      path: "/gps.latitude",
    };

    expect(dropOn(mapHooks, map, into)).toBeNull();
  });

  it("should be titled by the topic it follows", () => {
    expect(describeOf(mapHooks, cfg({ followTopic: "/gps" }))).toBe("/gps");
  });
});

describe("panels set to one topic", () => {
  it("should set Log to a topic of log messages only", () => {
    expect(
      dropOn(rosOutHooks, cfg({}), topic("/rosout", "rcl_interfaces/msg/Log")),
    ).toEqual({ topicToRender: "/rosout" });
    expect(
      dropOn(rosOutHooks, cfg({}), topic("/odom", "nav_msgs/Odometry")),
    ).toBeNull();
  });

  it("should set Diagnostics to a topic of diagnostics only", () => {
    const diagnostics = topic(
      "/diagnostics",
      "diagnostic_msgs/msg/DiagnosticArray",
    );

    expect(dropOn(diagnosticSummaryHooks, cfg({}), diagnostics)).toEqual({
      topicToRender: "/diagnostics",
    });
    expect(dropOn(diagnosticStatusHooks, cfg({}), diagnostics)).toEqual({
      topicToRender: "/diagnostics",
    });
  });

  it("should title Diagnostic Status by its hardware, else its topic", () => {
    expect(
      describeOf(
        diagnosticStatusHooks,
        cfg({ selectedHardwareId: "motor1", topicToRender: "/diagnostics" }),
      ),
    ).toBe("motor1");
    expect(
      describeOf(diagnosticStatusHooks, cfg({ topicToRender: "/diagnostics" })),
    ).toBe("/diagnostics");
  });

  it("should set Teleop to a topic of velocities only", () => {
    expect(
      dropOn(
        teleopHooks,
        cfg({}),
        topic("/cmd_vel", "geometry_msgs/msg/Twist"),
      ),
    ).toEqual({ topic: "/cmd_vel" });
    expect(
      dropOn(
        teleopHooks,
        cfg({}),
        topic("/cmd", "geometry_msgs/msg/TwistStamped"),
      ),
    ).toBeNull();
  });

  it("should set Publish to the topic and its schema, refusing paths", () => {
    expect(
      dropOn(
        publishHooks,
        cfg({}),
        topic("/goal", "geometry_msgs/msg/PoseStamped"),
      ),
    ).toEqual({
      topicName: "/goal",
      datatype: "geometry_msgs/msg/PoseStamped",
    });
    expect(dropOn(publishHooks, cfg({}), path("/goal.pose"))).toBeNull();
  });

  it("should take nothing dropped on Service Call", () => {
    expect(callServiceHooks.acceptDrop).toBeUndefined();
    expect(describeOf(callServiceHooks, cfg({ serviceName: "/reset" }))).toBe(
      "/reset",
    );
  });

  it("should title Variable Slider by its variable, as $name", () => {
    expect(describeOf(sliderHooks, cfg({ globalVariableName: "k" }))).toBe(
      "$k",
    );
    expect(describeOf(sliderHooks, cfg({ globalVariableName: "" }))).toBeNull();
  });
});

describe("panelTypeFor", () => {
  it("should open pictures and video in Image", () => {
    expect(panelTypeFor(topic("/cam", "sensor_msgs/msg/CompressedImage"))).toBe(
      "Image",
    );
    expect(panelTypeFor(topic("/v", "foxglove_msgs/msg/CompressedVideo"))).toBe(
      "Image",
    );
  });

  it("should open what 3D draws, and transforms, in 3D", () => {
    expect(panelTypeFor(topic("/scan", "sensor_msgs/msg/LaserScan"))).toBe(
      "3D",
    );
    expect(panelTypeFor(topic("/tf", "tf2_msgs/msg/TFMessage"))).toBe("3D");
  });

  it("should open poses alone as raw messages, not in 3D", () => {
    expect(panelTypeFor(topic("/goal", "geometry_msgs/msg/PoseStamped"))).toBe(
      "RawMessages",
    );
  });

  it("should open fixes and GeoJSON in Map", () => {
    expect(panelTypeFor(topic("/gps", "sensor_msgs/msg/NavSatFix"))).toBe(
      "map",
    );
    expect(panelTypeFor(topic("/zones", "foxglove.GeoJSON"))).toBe("map");
  });

  it("should open log messages in Log and diagnostics in Diagnostics", () => {
    expect(panelTypeFor(topic("/rosout", "rosgraph_msgs/Log"))).toBe("RosOut");
    expect(
      panelTypeFor(topic("/diagnostics", "diagnostic_msgs/DiagnosticArray")),
    ).toBe("DiagnosticSummary");
  });

  it("should open one number in Plot, as a path or a whole message", () => {
    expect(panelTypeFor(path("/odom.twist.linear.x"))).toBe("Plot");
    expect(panelTypeFor(topic("/battery", "std_msgs/msg/Float32"))).toBe(
      "Plot",
    );
  });

  it("should open a path into a picture by what it reaches, not as a picture", () => {
    expect(
      panelTypeFor({
        ...topic("/cam", "sensor_msgs/msg/Image"),
        path: "/cam.width",
      }),
    ).toBe("Plot");
  });

  it("should open anything else as raw messages", () => {
    expect(panelTypeFor(topic("/odom", "nav_msgs/msg/Odometry"))).toBe(
      "RawMessages",
    );
    expect(panelTypeFor(path("/odom.header.frame_id", false))).toBe(
      "RawMessages",
    );
  });
});
