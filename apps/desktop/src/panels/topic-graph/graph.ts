/**
 * Topic Graph's rules, free of React: which nodes, topics and services are drawn for
 * the panel's settings, and where, laid out in layers as Foxglove's dagre layout lays
 * them out (publishers, then their topics, then subscribers), without a library.
 *
 * The layout is the usual layered one: cycles broken by turning back edges round, each
 * vertex given a layer as soon as its inputs allow and sources pulled down to just
 * above what they feed, long edges split by invisible points so they route between
 * vertices, layers ordered by the mean place of their neighbours over a few sweeps,
 * and each vertex placed as near the mean of its neighbours as its layer allows.
 */

/** What Topic Graph keeps, under the names Foxglove's panel uses for its options. */
export interface TopicGraphConfig {
  /** Which topics are drawn. */
  topicVisibility: TopicVisibility;
  /** Whether services are drawn, each under the nodes answering it. */
  showServices: boolean;
  /** Left to right rather than top to bottom. */
  lrOrientation: boolean;
}

/** Which topics are drawn, as Foxglove names the choices. */
export type TopicVisibility =
  | "all"
  | "published"
  | "subscribed"
  | "connected"
  | "disconnected-pub"
  | "disconnected-sub"
  | "none";

export const VISIBILITY_LABELS: Record<TopicVisibility, string> = {
  all: "All topics",
  published: "Published topics",
  subscribed: "Subscribed topics",
  connected: "Connected topics",
  "disconnected-pub": "Published, with no subscriber",
  "disconnected-sub": "Subscribed, with no publisher",
  none: "No topics: nodes joined directly",
};

/** The connection graph as the `topic_graph` processor gives it. */
export interface GraphAnswer {
  topics: { name: string; publishers: string[]; subscribers: string[] }[];
  services: { name: string; providers: string[] }[];
}

export type VertexKind = "node" | "topic";

export interface Vertex {
  id: string;
  kind: VertexKind;
  label: string;
  /**
   * For a node with services shown, the services it answers, listed under its name.
   * Drawn as rows of the node rather than as vertices of their own: a ROS 2 node
   * answers seven or eight parameter services, and seventy-odd services in one layer
   * made the bench's graph 21,000 pixels across.
   */
  services: string[];
  width: number;
  height: number;
  /** Its centre, once laid out. */
  x: number;
  y: number;
}

export interface Edge {
  from: string;
  to: string;
  /** The line drawn, as SVG path data, once laid out. */
  path: string;
}

export interface Laid {
  vertices: Vertex[];
  edges: Edge[];
  width: number;
  height: number;
}

/** How wide a label is drawn, in pixels. */
export type Measure = (text: string) => number;

const HEIGHT = 24;
/** Each service listed in a node. */
export const SERVICE_ROW = 16;
/** Services are listed a size smaller than names. */
const SERVICE_TEXT = 11 / 12;
const PAD_X = 10;
/** Between vertices of a layer. */
const GAP = 14;
/** Between layers. */
const LAYER_GAP = 48;
const SWEEPS = 8;

const nodeId = (name: string) => `n:${name}`;
const topicId = (name: string) => `t:${name}`;
/** The id a service listed in a node is hovered by. */
export const serviceId = (name: string) => `s:${name}`;

function shownTopic(
  visibility: TopicVisibility,
  topic: GraphAnswer["topics"][number],
): boolean {
  const pub = topic.publishers.length > 0;
  const sub = topic.subscribers.length > 0;
  switch (visibility) {
    case "all":
      return true;
    case "published":
      return pub;
    case "subscribed":
      return sub;
    case "connected":
      return pub && sub;
    case "disconnected-pub":
      return pub && !sub;
    case "disconnected-sub":
      return sub && !pub;
    case "none":
      return false;
  }
}

/** The vertices and edges drawn for `config`, not yet placed. */
export function buildGraph(
  answer: GraphAnswer,
  config: TopicGraphConfig,
  measure: Measure,
): { vertices: Vertex[]; edges: Omit<Edge, "path">[] } {
  const vertices = new Map<string, Vertex>();
  const edges: Omit<Edge, "path">[] = [];
  const seen = new Set<string>();
  const add = (id: string, kind: VertexKind, label: string) => {
    if (vertices.has(id)) return;
    vertices.set(id, {
      id,
      kind,
      label,
      services: [],
      width: Math.ceil(measure(label)) + PAD_X * 2,
      height: HEIGHT,
      x: 0,
      y: 0,
    });
  };
  const join = (from: string, to: string) => {
    const key = `${from}\n${to}`;
    if (from === to || seen.has(key)) return;
    seen.add(key);
    edges.push({ from, to });
  };
  for (const topic of answer.topics) {
    if (config.topicVisibility === "none") {
      for (const node of [...topic.publishers, ...topic.subscribers])
        add(nodeId(node), "node", node);
      for (const from of topic.publishers)
        for (const to of topic.subscribers) join(nodeId(from), nodeId(to));
      continue;
    }
    if (!shownTopic(config.topicVisibility, topic)) continue;
    add(topicId(topic.name), "topic", topic.name);
    for (const node of topic.publishers) {
      add(nodeId(node), "node", node);
      join(nodeId(node), topicId(topic.name));
    }
    for (const node of topic.subscribers) {
      add(nodeId(node), "node", node);
      join(topicId(topic.name), nodeId(node));
    }
  }
  if (config.showServices) {
    for (const service of answer.services) {
      for (const node of service.providers) {
        add(nodeId(node), "node", node);
        vertices.get(nodeId(node))?.services.push(service.name);
      }
    }
    for (const vertex of vertices.values()) {
      if (vertex.services.length === 0) continue;
      vertex.services.sort();
      const widest = Math.max(
        ...vertex.services.map((name) => measure(name) * SERVICE_TEXT),
      );
      vertex.width = Math.max(vertex.width, Math.ceil(widest) + PAD_X * 2);
      vertex.height = HEIGHT + vertex.services.length * SERVICE_ROW + 6;
    }
  }
  return { vertices: [...vertices.values()], edges };
}

/** `vertices` and `edges` placed in layers, top to bottom or left to right. */
export function layOut(
  vertices: Vertex[],
  edges: Omit<Edge, "path">[],
  leftToRight: boolean,
): Laid {
  const index = new Map(vertices.map((v, i) => [v.id, i]));
  const n = vertices.length;
  if (n === 0) return { vertices: [], edges: [], width: 0, height: 0 };

  // ── Cycles broken: an edge back to a vertex still being walked is turned round. ──
  const out: number[][] = vertices.map(() => []);
  const links = edges.map((e) => ({
    from: index.get(e.from) ?? 0,
    to: index.get(e.to) ?? 0,
  }));
  for (const [i, link] of links.entries()) out[link.from].push(i);
  const reversed = new Set<number>();
  const state = new Uint8Array(n); // 0 unseen, 1 on the walk, 2 done
  for (let start = 0; start < n; start++) {
    if (state[start] !== 0) continue;
    const stack: [number, number][] = [[start, 0]];
    state[start] = 1;
    while (stack.length > 0) {
      const top = stack[stack.length - 1];
      const [v, at] = top;
      if (at >= out[v].length) {
        state[v] = 2;
        stack.pop();
        continue;
      }
      top[1]++;
      const edge = out[v][at];
      const w = links[edge].to;
      if (state[w] === 1) reversed.add(edge);
      else if (state[w] === 0) {
        state[w] = 1;
        stack.push([w, 0]);
      }
    }
  }
  const dag = links.map((link, i) =>
    reversed.has(i) ? { from: link.to, to: link.from } : link,
  );
  const into: number[][] = vertices.map(() => []);
  const from: number[][] = vertices.map(() => []);
  for (const link of dag) {
    into[link.to].push(link.from);
    from[link.from].push(link.to);
  }

  // ── Layers: as soon as every input allows; sources just above what they feed. ──
  const layer = new Int32Array(n).fill(-1);
  const order = topological(n, into, from);
  for (const v of order)
    layer[v] = into[v].reduce((most, u) => Math.max(most, layer[u] + 1), 0);
  for (const v of order) {
    if (into[v].length > 0 || from[v].length === 0) continue;
    layer[v] = from[v].reduce((least, w) => Math.min(least, layer[w] - 1), 1e9);
  }
  const lowest = Math.min(...layer);
  for (let v = 0; v < n; v++) layer[v] -= lowest;
  const layers = Math.max(...layer) + 1;

  // ── Long edges split by points, one per layer crossed. ──
  type Point = { layer: number; size: number; x: number; y: number };
  const points: Point[] = vertices.map((v, i) => ({
    layer: layer[i],
    size: leftToRight ? v.height : v.width,
    x: 0,
    y: 0,
  }));
  const up: number[][] = vertices.map(() => []);
  const down: number[][] = vertices.map(() => []);
  const chains: number[][] = dag.map((link) => {
    const chain = [link.from];
    let previous = link.from;
    for (let l = layer[link.from] + 1; l < layer[link.to]; l++) {
      const dummy = points.length;
      points.push({ layer: l, size: 0, x: 0, y: 0 });
      up.push([]);
      down.push([]);
      down[previous].push(dummy);
      up[dummy].push(previous);
      chain.push(dummy);
      previous = dummy;
    }
    down[previous].push(link.to);
    up[link.to].push(previous);
    chain.push(link.to);
    return chain;
  });

  // ── Order within each layer: the mean place of neighbours, swept down and up. ──
  const rows: number[][] = Array.from({ length: layers }, () => []);
  const seenOrder = new Uint8Array(points.length);
  const visit = (p: number) => {
    if (seenOrder[p]) return;
    seenOrder[p] = 1;
    rows[points[p].layer].push(p);
    for (const q of down[p]) visit(q);
  };
  for (const v of order) if (into[v].length === 0) visit(v);
  for (let p = 0; p < points.length; p++) visit(p);
  const place = new Float64Array(points.length);
  const number = () => {
    for (const row of rows) for (const [i, p] of row.entries()) place[p] = i;
  };
  number();
  const mean = (neighbours: number[], fallback: number) =>
    neighbours.length === 0
      ? fallback
      : neighbours.reduce((sum, q) => sum + place[q], 0) / neighbours.length;
  for (let sweep = 0; sweep < SWEEPS; sweep++) {
    const downward = sweep % 2 === 0;
    const range = downward ? rows.slice(1) : rows.slice(0, -1).reverse();
    for (const row of range) {
      const key = new Map(
        row.map((p) => [p, mean(downward ? up[p] : down[p], place[p])]),
      );
      row.sort((a, b) => (key.get(a) ?? 0) - (key.get(b) ?? 0));
      for (const [i, p] of row.entries()) place[p] = i;
    }
  }
  number();

  // ── Across each layer: packed, then drawn towards the mean of neighbours. ──
  const across = new Float64Array(points.length);
  for (const row of rows) {
    let at = 0;
    for (const p of row) {
      across[p] = at + points[p].size / 2;
      at += points[p].size + GAP;
    }
  }
  const settle = (row: number[], neighbours: (p: number) => number[]) => {
    if (row.length === 0) return;
    // Each as near the mean of its neighbours as order and room allow, in the least
    // squares: with each place less the room before it, keeping order means keeping
    // those numbers rising, which pooling adjacent violators solves exactly.
    const room: number[] = [0];
    for (let i = 1; i < row.length; i++)
      room.push(
        room[i - 1] + (points[row[i - 1]].size + points[row[i]].size) / 2 + GAP,
      );
    const wanted = row.map((p, i) => {
      const near = neighbours(p);
      const mean =
        near.length === 0
          ? across[p]
          : near.reduce((sum, q) => sum + across[q], 0) / near.length;
      return mean - room[i];
    });
    const pools: { sum: number; count: number }[] = [];
    for (const value of wanted) {
      pools.push({ sum: value, count: 1 });
      while (pools.length > 1) {
        const last = pools[pools.length - 1];
        const before = pools[pools.length - 2];
        if (before.sum / before.count <= last.sum / last.count) break;
        before.sum += last.sum;
        before.count += last.count;
        pools.pop();
      }
    }
    let i = 0;
    for (const pool of pools) {
      const value = pool.sum / pool.count;
      for (let k = 0; k < pool.count; k++, i++)
        across[row[i]] = value + room[i];
    }
  };
  for (let pass = 0; pass < 6; pass++) {
    for (const row of rows.slice(1)) settle(row, (p) => up[p]);
    for (const row of rows.slice(0, -1).reverse()) settle(row, (p) => down[p]);
  }
  let left = Number.POSITIVE_INFINITY;
  let right = Number.NEGATIVE_INFINITY;
  for (let p = 0; p < points.length; p++) {
    left = Math.min(left, across[p] - points[p].size / 2);
    right = Math.max(right, across[p] + points[p].size / 2);
  }

  // ── Along: each layer as deep as its deepest vertex. ──
  const depth = new Float64Array(layers);
  for (const [i, v] of vertices.entries()) {
    const size = leftToRight ? v.width : v.height;
    depth[layer[i]] = Math.max(depth[layer[i]], size);
  }
  const start = new Float64Array(layers);
  for (let l = 1; l < layers; l++)
    start[l] = start[l - 1] + depth[l - 1] + LAYER_GAP;
  for (const [p, point] of points.entries()) {
    const along = start[point.layer] + depth[point.layer] / 2;
    const a = across[p] - left;
    point.x = leftToRight ? along : a;
    point.y = leftToRight ? a : along;
  }
  const placedVertices = vertices.map((v, i) => ({
    ...v,
    x: points[i].x,
    y: points[i].y,
  }));
  const totalAlong = start[layers - 1] + depth[layers - 1];
  const totalAcross = right - left;

  // ── Lines: from the edge of one vertex to the edge of the next, through the points. ──
  const placedEdges: Edge[] = edges.map((edge, i) => {
    let chain = chains[i].map((p) => points[p]);
    if (reversed.has(i)) chain = chain.slice().reverse();
    const sourceVertex = placedVertices[links[i].from];
    const targetVertex = placedVertices[links[i].to];
    return {
      ...edge,
      path: drawn(chain, sourceVertex, targetVertex, leftToRight),
    };
  });
  return {
    vertices: placedVertices,
    edges: placedEdges,
    width: leftToRight ? totalAlong : totalAcross,
    height: leftToRight ? totalAcross : totalAlong,
  };
}

/** Vertices in an order where every vertex comes after its inputs. */
function topological(n: number, into: number[][], from: number[][]): number[] {
  const waiting = into.map((inputs) => inputs.length);
  const ready: number[] = [];
  for (let v = 0; v < n; v++) if (waiting[v] === 0) ready.push(v);
  const out: number[] = [];
  while (ready.length > 0) {
    const v = ready.shift() as number;
    out.push(v);
    for (const w of from[v]) if (--waiting[w] === 0) ready.push(w);
  }
  return out;
}

/** A smooth line through `chain`, leaving and arriving at the vertices' edges. */
function drawn(
  chain: { x: number; y: number }[],
  source: Vertex,
  target: Vertex,
  leftToRight: boolean,
): string {
  const along = (p: { x: number; y: number }) => (leftToRight ? p.x : p.y);
  const half = (v: Vertex) => (leftToRight ? v.width / 2 : v.height / 2);
  const points = chain.map((p) => ({ x: p.x, y: p.y }));
  const first = points[0];
  const last = points[points.length - 1];
  const second = points[1] ?? last;
  const beforeLast = points[points.length - 2] ?? first;
  const outward = along(second) >= along(first) ? 1 : -1;
  const inward = along(last) >= along(beforeLast) ? 1 : -1;
  if (leftToRight) {
    // Joined at the name, which tops a node listing its services.
    const named = (v: Vertex) => v.y - v.height / 2 + HEIGHT / 2;
    first.y = named(source);
    last.y = named(target);
    first.x += outward * half(source);
    last.x -= inward * (half(target) + 2);
  } else {
    first.y += outward * half(source);
    last.y -= inward * (half(target) + 2);
  }
  let d = `M${first.x.toFixed(1)},${first.y.toFixed(1)}`;
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1];
    const b = points[i];
    if (leftToRight) {
      const mid = (a.x + b.x) / 2;
      d += ` C${mid.toFixed(1)},${a.y.toFixed(1)} ${mid.toFixed(1)},${b.y.toFixed(1)} ${b.x.toFixed(1)},${b.y.toFixed(1)}`;
    } else {
      const mid = (a.y + b.y) / 2;
      d += ` C${a.x.toFixed(1)},${mid.toFixed(1)} ${b.x.toFixed(1)},${mid.toFixed(1)} ${b.x.toFixed(1)},${b.y.toFixed(1)}`;
    }
  }
  return d;
}

/** The vertices and edges touching `id`, to pick out when it is hovered. */
export function touching(
  laid: Laid,
  id: string | null,
): { vertices: Set<string>; edges: Set<number> } {
  const vertices = new Set<string>();
  const edges = new Set<number>();
  if (id === null) return { vertices, edges };
  if (id.startsWith("s:")) {
    // A service picks out the nodes answering it.
    const name = id.slice(2);
    for (const v of laid.vertices)
      if (v.services.includes(name)) vertices.add(v.id);
    return { vertices, edges };
  }
  vertices.add(id);
  for (const [i, edge] of laid.edges.entries()) {
    if (edge.from === id || edge.to === id) {
      edges.add(i);
      vertices.add(edge.from);
      vertices.add(edge.to);
    }
  }
  return { vertices, edges };
}
