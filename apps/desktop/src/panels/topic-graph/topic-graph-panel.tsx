"use client";

import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { HAIRLINE, PILL_BUTTON } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import {
  buildGraph,
  type GraphAnswer,
  type Laid,
  layOut,
  SERVICE_ROW,
  serviceId,
  type TopicGraphConfig,
  touching,
  type Vertex,
} from "./graph";

/** How often the processor is asked whether the graph changed. */
const ASK_EVERY_MS = 1000;
/** Room kept round the graph when it is fitted to the panel. */
const MARGIN = 24;
/** The most a fitted graph is enlarged. */
const MOST_FIT = 1.25;
/**
 * The least a graph is shrunk to fit: below it, names (12 px, services 11 px) fall under
 * 11 px and cannot be read at a bench, so a larger graph is shown from its start at this
 * size, to be moved by hand or zoomed out with the buttons.
 */
const LEAST_FIT = 1;
/** How much each press of + or − zooms. */
const ZOOM_STEP = 1.25;
const LEAST_ZOOM = 0.05;
const MOST_ZOOM = 4;

type Heard =
  | { state: "waiting" }
  | { state: "none"; why: string }
  | { state: "graph"; revision: number; graph: GraphAnswer };

type Answer =
  | { state: "waiting" }
  | { state: "none"; why: string }
  | ({ state: "graph"; revision: number } & Partial<GraphAnswer>);

interface View {
  x: number;
  y: number;
  k: number;
}

let measurer: CanvasRenderingContext2D | null = null;
/** How wide `text` is drawn at the graph's size, in the app's face. */
function measure(text: string): number {
  if (!measurer) {
    measurer = document.createElement("canvas").getContext("2d");
    if (measurer)
      measurer.font = `12px ${getComputedStyle(document.body).fontFamily}`;
  }
  return measurer ? measurer.measureText(text).width : text.length * 6.5;
}

/**
 * Foxglove's Topic Graph: the source's ROS nodes, the topics they publish and subscribe
 * to, and the services they answer, laid out in layers from publishers to subscribers.
 * Drag to move it, pinch or Ctrl and the wheel to zoom, double-click to fit it again;
 * hovering a node, topic or service picks out its lines and says what it is.
 */
export default function TopicGraphPanel({
  context,
}: PanelProps<TopicGraphConfig>) {
  const { data, config, setConfig, topics, source } = context;
  const [heard, setHeard] = useState<Heard>({ state: "waiting" });
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    data.want([]);
    let alive = true;
    let revision: number | null = null;
    (async () => {
      while (alive) {
        try {
          const got: Answer | ArrayBuffer = await data.ask<Answer>(
            "topic_graph",
            {
              since: revision,
            },
          );
          if (!alive) return;
          if (!(got instanceof ArrayBuffer)) {
            setProblem(null);
            if (got.state === "graph") {
              if (got.topics && got.services) {
                revision = got.revision;
                const graph = { topics: got.topics, services: got.services };
                setHeard({ state: "graph", revision: got.revision, graph });
              }
            } else {
              revision = null;
              setHeard((now) =>
                now.state === got.state &&
                (got.state !== "none" ||
                  (now.state === "none" && now.why === got.why))
                  ? now
                  : got,
              );
            }
          }
        } catch (error) {
          if (!alive) return;
          setProblem(error instanceof Error ? error.message : String(error));
        }
        await new Promise((r) => setTimeout(r, ASK_EVERY_MS));
      }
    })();
    return () => {
      alive = false;
    };
  }, [data]);

  const laid = useMemo<Laid | null>(() => {
    if (heard.state !== "graph") return null;
    const built = buildGraph(heard.graph, config, measure);
    return layOut(built.vertices, built.edges, config.lrOrientation);
  }, [heard, config]);

  const schemaOf = useMemo(
    () => new Map(topics.map((t) => [t.name, t.schemaName])),
    [topics],
  );

  return (
    <div
      data-testid="topic-graph"
      className="relative flex size-full flex-col overflow-hidden text-[12px]"
    >
      {problem && (
        <p className="px-3 pt-2 text-pretty text-red-700" role="alert">
          {problem}
        </p>
      )}
      {heard.state === "waiting" && (
        <Quiet>Asking the source for its graph…</Quiet>
      )}
      {heard.state === "none" && <Quiet>{heard.why}</Quiet>}
      {heard.state === "graph" &&
        laid &&
        (laid.vertices.length > 0 ? (
          <Drawing
            laid={laid}
            heard={heard.graph}
            schemaOf={schemaOf}
            services={config.showServices}
            onServices={(showServices) =>
              setConfig((now) => ({ ...now, showServices }))
            }
          />
        ) : (
          <Quiet>
            {heard.graph.topics.length === 0 &&
            heard.graph.services.length === 0
              ? source.kind === "bridge"
                ? "The bridge sent an empty graph. foxglove_bridge on ROS 2 sends its graph the next time a node starts or stops."
                : "The source has no nodes to show."
              : "Nothing to draw with these settings: change which topics are shown."}
          </Quiet>
        ))}
    </div>
  );
}

function Quiet({ children }: { children: React.ReactNode }) {
  return <p className="px-3 py-2 text-pretty text-zinc-500">{children}</p>;
}

/** The graph, moved and zoomed by hand, its lines picked out under the pointer. */
function Drawing({
  laid,
  heard,
  schemaOf,
  services,
  onServices,
}: {
  laid: Laid;
  heard: GraphAnswer;
  schemaOf: ReadonlyMap<string, string>;
  services: boolean;
  onServices: (shown: boolean) => void;
}) {
  const frame = useRef<HTMLDivElement>(null);
  const layer = useRef<SVGGElement>(null);
  const view = useRef<View>({ x: 0, y: 0, k: 1 });
  // Fitted until moved by hand; a fitted graph is fitted again as it or the panel changes.
  const [fitted, setFitted] = useState(true);
  const fittedRef = useRef(true);
  fittedRef.current = fitted;
  const [hovered, setHovered] = useState<string | null>(null);

  const apply = useCallback(() => {
    const { x, y, k } = view.current;
    layer.current?.setAttribute(
      "transform",
      `translate(${x.toFixed(2)},${y.toFixed(2)}) scale(${k.toFixed(4)})`,
    );
  }, []);

  const fit = useCallback(() => {
    const box = frame.current?.getBoundingClientRect();
    if (!box || box.width === 0 || laid.width === 0) return;
    const k = Math.max(
      LEAST_FIT,
      Math.min(
        MOST_FIT,
        (box.width - MARGIN * 2) / laid.width,
        (box.height - MARGIN * 2) / laid.height,
      ),
    );
    const across = box.width - laid.width * k;
    const down = box.height - laid.height * k;
    view.current = {
      k,
      x: across >= 0 ? across / 2 : MARGIN,
      y: down >= 0 ? down / 2 : MARGIN,
    };
    apply();
  }, [laid, apply]);

  useEffect(() => {
    if (fittedRef.current) fit();
  }, [fit]);
  useEffect(() => {
    const element = frame.current;
    if (!element) return;
    const observer = new ResizeObserver(() => {
      if (fittedRef.current) fit();
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [fit]);

  // The wheel zooms with a pinch or Ctrl, and moves the graph otherwise. It must be
  // able to keep the page from scrolling, which React's own listener cannot.
  useEffect(() => {
    const element = frame.current;
    if (!element) return;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const v = view.current;
      if (event.ctrlKey || event.metaKey) {
        const box = element.getBoundingClientRect();
        const px = event.clientX - box.left;
        const py = event.clientY - box.top;
        const k = Math.min(
          MOST_ZOOM,
          Math.max(LEAST_ZOOM, v.k * Math.exp(-event.deltaY * 0.01)),
        );
        view.current = {
          k,
          x: px - ((px - v.x) * k) / v.k,
          y: py - ((py - v.y) * k) / v.k,
        };
      } else {
        view.current = { ...v, x: v.x - event.deltaX, y: v.y - event.deltaY };
      }
      apply();
      setFitted(false);
    };
    element.addEventListener("wheel", onWheel, { passive: false });
    return () => element.removeEventListener("wheel", onWheel);
  }, [apply]);

  /** Zooms about the middle of the panel, as the buttons and keys do. */
  const zoomBy = useCallback(
    (factor: number) => {
      const box = frame.current?.getBoundingClientRect();
      if (!box) return;
      const v = view.current;
      const k = Math.min(MOST_ZOOM, Math.max(LEAST_ZOOM, v.k * factor));
      const px = box.width / 2;
      const py = box.height / 2;
      view.current = {
        k,
        x: px - ((px - v.x) * k) / v.k,
        y: py - ((py - v.y) * k) / v.k,
      };
      apply();
      setFitted(false);
    },
    [apply],
  );
  const fitAgain = () => {
    setFitted(true);
    fit();
  };
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === "+" || event.key === "=") zoomBy(ZOOM_STEP);
    else if (event.key === "-" || event.key === "_") zoomBy(1 / ZOOM_STEP);
    else if (event.key === "0") fitAgain();
    else return;
    event.preventDefault();
  };

  const drag = useRef<{ id: number; x: number; y: number } | null>(null);
  const onPointerDown = (event: React.PointerEvent) => {
    if (event.button !== 0) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { id: event.pointerId, x: event.clientX, y: event.clientY };
  };
  const onPointerMove = (event: React.PointerEvent) => {
    const at = drag.current;
    if (!at || at.id !== event.pointerId) return;
    const v = view.current;
    view.current = {
      ...v,
      x: v.x + event.clientX - at.x,
      y: v.y + event.clientY - at.y,
    };
    drag.current = { ...at, x: event.clientX, y: event.clientY };
    apply();
    if (fittedRef.current) setFitted(false);
  };
  const onPointerUp = (event: React.PointerEvent) => {
    if (drag.current?.id === event.pointerId) drag.current = null;
  };

  const picked = useMemo(() => touching(laid, hovered), [laid, hovered]);
  const anyPicked = hovered !== null;
  const words = hovered ? said(hovered, laid, heard, schemaOf) : null;

  return (
    <div
      ref={frame}
      role="application"
      // biome-ignore lint/a11y/noNoninteractiveTabindex: focused to zoom with + and − and fit with 0, as the buttons do
      tabIndex={0}
      aria-label="Topic graph: drag to move, + and − to zoom, 0 to fit"
      onKeyDown={onKeyDown}
      className={`relative min-h-0 flex-1 cursor-grab touch-none select-none active:cursor-grabbing ${FOCUS_INSET}`}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onDoubleClick={() => {
        setFitted(true);
        fit();
      }}
    >
      <svg
        className="absolute inset-0 size-full"
        role="img"
        aria-label="The source's nodes, topics and services"
      >
        <defs>
          <marker
            id="topic-graph-arrow"
            viewBox="0 0 8 8"
            refX="7"
            refY="4"
            markerWidth="7"
            markerHeight="7"
            orient="auto-start-reverse"
          >
            <path d="M0,0 L8,4 L0,8 z" fill="#a1a1aa" />
          </marker>
          <marker
            id="topic-graph-arrow-picked"
            viewBox="0 0 8 8"
            refX="7"
            refY="4"
            markerWidth="7"
            markerHeight="7"
            orient="auto-start-reverse"
          >
            <path d="M0,0 L8,4 L0,8 z" fill="#6366f1" />
          </marker>
        </defs>
        <g ref={layer}>
          {laid.edges.map((edge, i) => {
            const on = picked.edges.has(i);
            return (
              <path
                key={`${edge.from}\n${edge.to}`}
                d={edge.path}
                fill="none"
                stroke={on ? "#6366f1" : "#d4d4d8"}
                strokeWidth={on ? 1.5 : 1}
                markerEnd={`url(#${on ? "topic-graph-arrow-picked" : "topic-graph-arrow"})`}
                opacity={anyPicked && !on ? 0.35 : 1}
                vectorEffect="non-scaling-stroke"
              />
            );
          })}
          {laid.vertices.map((vertex) => (
            <Shape
              key={vertex.id}
              vertex={vertex}
              picked={picked.vertices.has(vertex.id)}
              dim={anyPicked && !picked.vertices.has(vertex.id)}
              hovered={hovered}
              onHover={setHovered}
            />
          ))}
        </g>
      </svg>
      {words && (
        <p
          data-testid="topic-graph-said"
          className="pointer-events-none absolute bottom-2 left-3 max-w-[calc(100%-1.5rem)] truncate rounded-md bg-white/90 px-1.5 py-0.5 text-zinc-500"
        >
          {words}
        </p>
      )}
      <div
        role="toolbar"
        aria-label="Graph view"
        className="absolute top-2 right-2 flex items-center gap-1.5"
        onPointerDown={(event) => event.stopPropagation()}
        onDoubleClick={(event) => event.stopPropagation()}
      >
        <button
          type="button"
          data-testid="topic-graph-services"
          aria-pressed={services}
          onClick={() => onServices(!services)}
          title={
            services
              ? "Hide the services each node answers"
              : "List the services each node answers"
          }
          className={clsx(
            PILL_BUTTON,
            HAIRLINE,
            "bg-white px-3 tracking-tight",
            services
              ? "text-indigo-600 hover:bg-indigo-50"
              : "text-zinc-600 hover:bg-zinc-50",
          )}
        >
          Services
        </button>
        <div
          className={clsx(
            "flex h-7 items-center rounded-full bg-white",
            HAIRLINE,
          )}
        >
          <button
            type="button"
            data-testid="topic-graph-zoom-out"
            aria-label="Zoom out"
            title="Zoom out (−)"
            onClick={() => zoomBy(1 / ZOOM_STEP)}
            className={ZOOM_BUTTON}
          >
            −
          </button>
          <button
            type="button"
            data-testid="topic-graph-fit"
            aria-pressed={fitted}
            title="Fit the graph to the panel (0)"
            onClick={fitAgain}
            className={clsx(
              PILL_BUTTON,
              "rounded-none px-1.5 text-[12px] tracking-tight",
              fitted ? "text-zinc-400" : "text-zinc-700 hover:text-zinc-900",
            )}
          >
            Fit
          </button>
          <button
            type="button"
            data-testid="topic-graph-zoom-in"
            aria-label="Zoom in"
            title="Zoom in (+)"
            onClick={() => zoomBy(ZOOM_STEP)}
            className={ZOOM_BUTTON}
          >
            +
          </button>
        </div>
      </div>
    </div>
  );
}

/** The + and − at either end of the zoom pill. */
const ZOOM_BUTTON = clsx(
  PILL_BUTTON,
  "w-7 justify-center text-[15px] leading-none text-zinc-500 hover:bg-zinc-50 hover:text-zinc-900",
);

/** The keyboard's ring drawn inside the graph, which fills its panel to the edges. */
const FOCUS_INSET =
  "outline-none focus-visible:ring-2 focus-visible:ring-indigo-300 focus-visible:ring-inset";

const SHAPE = {
  node: { fill: "#ffffff", stroke: "#d4d4d8", text: "#18181b", round: 6 },
  topic: { fill: "#f4f4f5", stroke: "none", text: "#3f3f46", round: 12 },
} as const;

function Shape({
  vertex,
  picked,
  dim,
  hovered,
  onHover,
}: {
  vertex: Vertex;
  picked: boolean;
  dim: boolean;
  hovered: string | null;
  onHover: (id: string | null) => void;
}) {
  const look = SHAPE[vertex.kind];
  return (
    <g
      data-kind={vertex.kind}
      data-label={vertex.label}
      transform={`translate(${(vertex.x - vertex.width / 2).toFixed(1)},${(vertex.y - vertex.height / 2).toFixed(1)})`}
      opacity={dim ? 0.35 : 1}
      onPointerEnter={() => onHover(vertex.id)}
      onPointerLeave={() => onHover(null)}
    >
      <rect
        width={vertex.width}
        height={vertex.height}
        rx={look.round}
        fill={look.fill}
        stroke={picked ? "#6366f1" : look.stroke}
        strokeWidth={picked ? 1.5 : 1}
        vectorEffect="non-scaling-stroke"
      />
      <text
        x={vertex.width / 2}
        y={12}
        dominantBaseline="central"
        textAnchor="middle"
        fontSize={12}
        fill={picked && vertex.kind === "topic" ? "#4338ca" : look.text}
      >
        {vertex.label}
      </text>
      {vertex.services.length > 0 && (
        <line
          x1={6}
          x2={vertex.width - 6}
          y1={24.5}
          y2={24.5}
          stroke="#f4f4f5"
          vectorEffect="non-scaling-stroke"
        />
      )}
      {vertex.services.map((name, i) => {
        const id = serviceId(name);
        return (
          <text
            key={name}
            data-kind="service"
            data-label={name}
            x={10}
            y={24 + 3 + i * SERVICE_ROW + SERVICE_ROW / 2}
            dominantBaseline="central"
            fontSize={11}
            fill={hovered === id ? "#4338ca" : "#71717a"}
            onPointerEnter={() => onHover(id)}
            onPointerLeave={() => onHover(vertex.id)}
          >
            {name}
          </text>
        );
      })}
    </g>
  );
}

const count = (n: number, one: string, many: string) =>
  `${n} ${n === 1 ? one : many}`;

/** One line saying what is hovered and what it is joined to. */
function said(
  id: string,
  laid: Laid,
  heard: GraphAnswer,
  schemaOf: ReadonlyMap<string, string>,
): string | null {
  if (id.startsWith("s:")) {
    const name = id.slice(2);
    const service = heard.services.find((s) => s.name === name);
    return `Service ${name} · answered by ${service?.providers.join(", ") || "no node"}`;
  }
  const vertex = laid.vertices.find((v) => v.id === id);
  if (!vertex) return null;
  if (vertex.kind === "topic") {
    const topic = heard.topics.find((t) => t.name === vertex.label);
    const schema = schemaOf.get(vertex.label);
    return [
      `Topic ${vertex.label}`,
      schema,
      topic && count(topic.publishers.length, "publisher", "publishers"),
      topic && count(topic.subscribers.length, "subscriber", "subscribers"),
    ]
      .filter(Boolean)
      .join(" · ");
  }
  const publishes = heard.topics.filter((t) =>
    t.publishers.includes(vertex.label),
  ).length;
  const subscribes = heard.topics.filter((t) =>
    t.subscribers.includes(vertex.label),
  ).length;
  const answers = heard.services.filter((s) =>
    s.providers.includes(vertex.label),
  ).length;
  return [
    `Node ${vertex.label}`,
    `publishes ${count(publishes, "topic", "topics")}`,
    `subscribes to ${count(subscribes, "topic", "topics")}`,
    `answers ${count(answers, "service", "services")}`,
  ].join(" · ");
}
