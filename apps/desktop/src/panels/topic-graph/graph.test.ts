import { describe, expect, it } from "vitest";
import {
  buildGraph,
  type GraphAnswer,
  type Laid,
  layOut,
  SERVICE_ROW,
  serviceId,
  type TopicGraphConfig,
  type TopicVisibility,
  touching,
} from "./graph";

/** Ten pixels a character, so widths are easy to work out. */
const measure = (text: string) => text.length * 10;

const config = (over: Partial<TopicGraphConfig> = {}): TopicGraphConfig => ({
  topicVisibility: "all",
  showServices: false,
  lrOrientation: false,
  ...over,
});

/** A camera node publishing pictures a detector reads, and topics at either loose end. */
const bench: GraphAnswer = {
  topics: [
    { name: "/image", publishers: ["camera"], subscribers: ["detector"] },
    { name: "/debug", publishers: ["detector"], subscribers: [] },
    { name: "/cmd", publishers: [], subscribers: ["camera"] },
  ],
  services: [
    { name: "/camera/set_parameters", providers: ["camera"] },
    { name: "/camera/get_parameters", providers: ["camera"] },
  ],
};

const ids = (graph: { vertices: { id: string }[] }) =>
  graph.vertices.map((v) => v.id).sort();
const pairs = (graph: { edges: { from: string; to: string }[] }) =>
  graph.edges.map((e) => `${e.from} > ${e.to}`).sort();

describe("buildGraph", () => {
  it("should join each publisher to its topic and the topic to each subscriber", () => {
    const graph = buildGraph(bench, config(), measure);

    expect(pairs(graph)).toEqual([
      "n:camera > t:/image",
      "n:detector > t:/debug",
      "t:/cmd > n:camera",
      "t:/image > n:detector",
    ]);
  });

  it.each<[TopicVisibility, string[]]>([
    ["all", ["t:/cmd", "t:/debug", "t:/image"]],
    ["published", ["t:/debug", "t:/image"]],
    ["subscribed", ["t:/cmd", "t:/image"]],
    ["connected", ["t:/image"]],
    ["disconnected-pub", ["t:/debug"]],
    ["disconnected-sub", ["t:/cmd"]],
  ])("should draw the topics %s asks for", (visibility, topics) => {
    const graph = buildGraph(
      bench,
      config({ topicVisibility: visibility }),
      measure,
    );

    expect(ids(graph).filter((id) => id.startsWith("t:"))).toEqual(topics);
  });

  it("should join nodes directly when no topics are drawn", () => {
    const graph = buildGraph(
      bench,
      config({ topicVisibility: "none" }),
      measure,
    );

    expect(ids(graph)).toEqual(["n:camera", "n:detector"]);
    expect(pairs(graph)).toEqual(["n:camera > n:detector"]);
  });

  it("should draw each node and each edge once, however many topics name them", () => {
    const twice: GraphAnswer = {
      topics: [
        { name: "/a", publishers: ["p", "p"], subscribers: ["s"] },
        { name: "/b", publishers: ["p"], subscribers: ["s"] },
      ],
      services: [],
    };

    const graph = buildGraph(
      twice,
      config({ topicVisibility: "none" }),
      measure,
    );

    expect(ids(graph)).toEqual(["n:p", "n:s"]);
    expect(pairs(graph)).toEqual(["n:p > n:s"]);
  });

  it("should not join a node to itself when it reads what it publishes", () => {
    const loop: GraphAnswer = {
      topics: [{ name: "/a", publishers: ["p"], subscribers: ["p"] }],
      services: [],
    };

    const graph = buildGraph(
      loop,
      config({ topicVisibility: "none" }),
      measure,
    );

    expect(graph.edges).toEqual([]);
  });

  it("should size a vertex to its name with room either side", () => {
    const graph = buildGraph(bench, config(), measure);

    expect(graph.vertices.find((v) => v.id === "t:/image")).toMatchObject({
      width: 60 + 20,
      height: 24,
    });
  });

  it("should list no services when they are off", () => {
    const graph = buildGraph(bench, config(), measure);

    expect(graph.vertices.every((v) => v.services.length === 0)).toBe(true);
  });

  it("should list the services a node answers under it, in order, when they are on", () => {
    const graph = buildGraph(bench, config({ showServices: true }), measure);

    expect(graph.vertices.find((v) => v.id === "n:camera")?.services).toEqual([
      "/camera/get_parameters",
      "/camera/set_parameters",
    ]);
  });

  it("should make a node listing services tall and wide enough for them", () => {
    const graph = buildGraph(bench, config({ showServices: true }), measure);
    const camera = graph.vertices.find((v) => v.id === "n:camera");

    expect(camera?.height).toBe(24 + 2 * SERVICE_ROW + 6);
    // Services are set at 11/12 of the name's size: 22 characters, 220 px at names' size.
    expect(camera?.width).toBe(Math.ceil(220 * (11 / 12)) + 20);
  });

  it("should draw a node that only answers services when they are on", () => {
    const lone: GraphAnswer = {
      topics: [],
      services: [{ name: "/reset", providers: ["supervisor"] }],
    };

    expect(
      ids(buildGraph(lone, config({ showServices: true }), measure)),
    ).toEqual(["n:supervisor"]);
  });
});

function laid(answer: GraphAnswer, over: Partial<TopicGraphConfig> = {}): Laid {
  const c = config(over);
  const graph = buildGraph(answer, c, measure);
  return layOut(graph.vertices, graph.edges, c.lrOrientation);
}

const at = (graph: Laid, id: string) => {
  const vertex = graph.vertices.find((v) => v.id === id);
  if (!vertex) throw new Error(`no ${id}`);
  return vertex;
};

/** A chain: talker → /chatter → listener. */
const chain: GraphAnswer = {
  topics: [
    { name: "/chatter", publishers: ["talker"], subscribers: ["listener"] },
  ],
  services: [],
};

describe("layOut", () => {
  it("should lay out nothing as nothing", () => {
    expect(layOut([], [], false)).toEqual({
      vertices: [],
      edges: [],
      width: 0,
      height: 0,
    });
  });

  it("should put publishers above their topics and topics above subscribers", () => {
    const graph = laid(chain);

    expect(at(graph, "n:talker").y).toBeLessThan(at(graph, "t:/chatter").y);
    expect(at(graph, "t:/chatter").y).toBeLessThan(at(graph, "n:listener").y);
  });

  it("should put them left to right when asked", () => {
    const graph = laid(chain, { lrOrientation: true });

    expect(at(graph, "n:talker").x).toBeLessThan(at(graph, "t:/chatter").x);
    expect(at(graph, "t:/chatter").x).toBeLessThan(at(graph, "n:listener").x);
    expect(new Set(graph.vertices.map((v) => v.y)).size).toBe(1);
  });

  it("should leave 48 pixels between layers", () => {
    const graph = laid(chain);
    const talker = at(graph, "n:talker");
    const topic = at(graph, "t:/chatter");

    expect(topic.y - topic.height / 2 - (talker.y + talker.height / 2)).toBe(
      48,
    );
  });

  it("should keep vertices of one layer apart by at least the gap", () => {
    const fan: GraphAnswer = {
      topics: [
        { name: "/a", publishers: ["p"], subscribers: ["s1", "s2", "s3"] },
      ],
      services: [],
    };
    const graph = laid(fan);
    const row = ["n:s1", "n:s2", "n:s3"]
      .map((id) => at(graph, id))
      .sort((a, b) => a.x - b.x);

    for (let i = 1; i < row.length; i++) {
      const gap =
        row[i].x - row[i].width / 2 - (row[i - 1].x + row[i - 1].width / 2);
      expect(gap).toBeGreaterThanOrEqual(14 - 1e-9);
    }
  });

  it("should centre a lone publisher over the subscribers it feeds", () => {
    const fan: GraphAnswer = {
      topics: [{ name: "/a", publishers: ["p"], subscribers: ["s1", "s2"] }],
      services: [],
    };

    const graph = laid(fan, { topicVisibility: "none" });
    const mid = (at(graph, "n:s1").x + at(graph, "n:s2").x) / 2;

    expect(at(graph, "n:p").x).toBeCloseTo(mid, 6);
  });

  it("should pull a source down to just above what it feeds", () => {
    // a → b → c → d, and e → d: e sits in c's layer, not the top.
    const graph = laid(
      {
        topics: [
          { name: "/1", publishers: ["a"], subscribers: ["b"] },
          { name: "/2", publishers: ["b"], subscribers: ["c"] },
          { name: "/3", publishers: ["c", "e"], subscribers: ["d"] },
        ],
        services: [],
      },
      { topicVisibility: "none" },
    );

    expect(at(graph, "n:e").y).toBe(at(graph, "n:c").y);
  });

  it("should lay out a cycle, drawing every edge", () => {
    const cycle: GraphAnswer = {
      topics: [
        { name: "/x", publishers: ["a"], subscribers: ["b"] },
        { name: "/y", publishers: ["b"], subscribers: ["a"] },
      ],
      services: [],
    };

    const graph = laid(cycle);

    expect(graph.edges).toHaveLength(4);
    expect(graph.edges.every((e) => e.path.startsWith("M"))).toBe(true);
    expect(graph.vertices.every((v) => Number.isFinite(v.x + v.y))).toBe(true);
  });

  it("should lay a cycle out in layers by turning one edge round", () => {
    const cycle: GraphAnswer = {
      topics: [
        { name: "/x", publishers: ["a"], subscribers: ["b"] },
        { name: "/y", publishers: ["b"], subscribers: ["a"] },
      ],
      services: [],
    };

    const graph = laid(cycle);

    // a, /x, b and /y one below another, not all in one row.
    expect(new Set(graph.vertices.map((v) => v.y)).size).toBe(4);
  });

  it("should route an edge that crosses layers through a point in each", () => {
    // a → c directly, and a → b → c: the direct edge crosses b's layer.
    const graph = laid(
      {
        topics: [
          { name: "/1", publishers: ["a"], subscribers: ["b", "c"] },
          { name: "/2", publishers: ["b"], subscribers: ["c"] },
        ],
        services: [],
      },
      { topicVisibility: "none" },
    );
    const curves = (from: string, to: string) =>
      graph.edges.find((e) => e.from === from && e.to === to)?.path.split("C")
        .length;

    expect(curves("n:a", "n:c")).toBe(3);
    expect(curves("n:a", "n:b")).toBe(2);
  });

  it("should start a line at the bottom of its source and end it above its target", () => {
    const graph = laid(chain);
    const talker = at(graph, "n:talker");
    const topic = at(graph, "t:/chatter");
    const path = graph.edges.find((e) => e.from === "n:talker")?.path ?? "";
    const numbers = path.match(/-?\d+(\.\d+)?/g)?.map(Number) ?? [];

    expect(numbers.slice(0, 2)).toEqual([
      Number(talker.x.toFixed(1)),
      Number((talker.y + talker.height / 2).toFixed(1)),
    ]);
    expect(numbers.slice(-2)).toEqual([
      Number(topic.x.toFixed(1)),
      Number((topic.y - topic.height / 2 - 2).toFixed(1)),
    ]);
  });

  it("should join a node listing services at its name when left to right", () => {
    const graph = laid(bench, { lrOrientation: true, showServices: true });
    const camera = at(graph, "n:camera");
    const path = graph.edges.find((e) => e.from === "n:camera")?.path ?? "";
    const [, y] = path.match(/-?\d+(\.\d+)?/g)?.map(Number) ?? [];

    expect(y).toBe(Number((camera.y - camera.height / 2 + 12).toFixed(1)));
  });

  it("should be as large as what it holds", () => {
    const graph = laid(bench);
    const right = Math.max(...graph.vertices.map((v) => v.x + v.width / 2));
    const bottom = Math.max(...graph.vertices.map((v) => v.y + v.height / 2));
    const left = Math.min(...graph.vertices.map((v) => v.x - v.width / 2));
    const top = Math.min(...graph.vertices.map((v) => v.y - v.height / 2));

    expect([left, top]).toEqual([0, 0]);
    expect(right).toBeLessThanOrEqual(graph.width + 1e-9);
    expect(bottom).toBe(graph.height);
  });
});

describe("touching", () => {
  const graph = laid(bench, { showServices: true });

  it("should pick out nothing when nothing is hovered", () => {
    expect(touching(graph, null)).toEqual({
      vertices: new Set(),
      edges: new Set(),
    });
  });

  it("should pick out a vertex, its edges and the vertices at their other ends", () => {
    const picked = touching(graph, "t:/image");

    expect(picked.vertices).toEqual(
      new Set(["t:/image", "n:camera", "n:detector"]),
    );
    expect(
      [...picked.edges]
        .map((i) => `${graph.edges[i].from} > ${graph.edges[i].to}`)
        .sort(),
    ).toEqual(["n:camera > t:/image", "t:/image > n:detector"]);
  });

  it("should pick out the nodes answering a service, and no edges", () => {
    const picked = touching(graph, serviceId("/camera/set_parameters"));

    expect(picked).toEqual({
      vertices: new Set(["n:camera"]),
      edges: new Set(),
    });
  });
});
