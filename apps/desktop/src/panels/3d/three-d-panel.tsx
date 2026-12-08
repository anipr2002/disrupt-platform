"use client";

import {
  type KeyboardEvent,
  type PointerEvent,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { InlineCode } from "@/components/ui/inline-code";
import { FLOATING, FOCUS, NUMBER, PILL_BUTTON } from "@/components/ui/styles";
import type { ComparedRecording } from "@/lib/live/compare";
import {
  applyKey,
  type Orbit,
  panned,
  turned,
  viewKey,
  zoomed,
} from "@/lib/scene/view";
import { redrawsWith } from "@/lib/video-export/redraw";
import type { PanelProps, Topic } from "../context";
import { decodeAnswer, type FrameEntry, type ThreeDAnswer } from "./answer";
import {
  type ClickTool,
  clickKey,
  clicksFor,
  measured,
  type PublishType,
  publication,
  publishOf,
  schemaFor,
  type Vec3,
} from "./click";
import { ownTopics, wantedWithTwins, withTwins } from "./compare";
import {
  CAMERA_INFO_DEFAULTS,
  cameraInfoFor,
  cameraOf,
  DEFAULT_CAMERA,
  DEFAULT_POINT_SIZE,
  DEFAULT_URDF,
  hasPoints,
  IMAGE_DEFAULTS,
  isDrawn,
  kindOf,
  orbitOf,
  startsHidden,
  type ThreeDConfig,
  type TopicConfig,
  topicShown,
  urdfLayer,
} from "./config";
import { ThreeDRenderer } from "./renderer";

/** Degrees the view turns for each pixel dragged. */
const TURN_PER_PIXEL = 0.35;
/** The most points asked for, however large the view: the engine's limit. */
const MOST_POINTS = 1_000_000;
/** How long after the camera stops moving it is kept in the settings. */
const KEEP_CAMERA_MS = 400;
/** Pixels a press may move and still be a click of a tool, not a turn of the view. */
const CLICK_SLOP = 4;

const PUBLISH_LABELS: Record<PublishType, string> = {
  point: "Publish point",
  pose: "Publish pose",
  pose_estimate: "Publish pose estimate",
};

/** What a tool asks for next, by how many points it has. */
function toolHint(tool: ClickTool, type: PublishType, placed: number): string {
  if (tool === "measure")
    return placed === 0
      ? "Click the first point on the ground"
      : placed === 1
        ? "Click the second point"
        : "Click to measure again";
  if (type === "point") return "Click where the point is";
  return placed === 0 ? "Click where the pose is" : "Click where it faces";
}

/** A length in metres, to the millimetre, padded so its width never changes. */
const metres = (v: number): string => v.toFixed(3).padStart(9, "\u2007");

/** What a click published, or why it could not. */
type Outcome = { ok: true; text: string } | { ok: false; text: string };

/**
 * Whether someone measuring the panel asked, by setting `__measureThreeD` on the window,
 * for what applying an answer and drawing a frame cost: User Timing entries pile up, so
 * they are written only then.
 */
const measuring = (): boolean =>
  (globalThis as { __measureThreeD?: boolean }).__measureThreeD === true;

/** What the overlays show; changes only when what is missing or chosen changes. */
interface Status {
  displayFrame: string | null;
  fixedFrame: string | null;
  /** Drawn in the first message's frame, since no transform names any frame. */
  noTransforms: boolean;
  frames: string[];
  problems: string[];
  waiting: string | null;
}

/** No recordings compared. */
const NONE_COMPARED: readonly ComparedRecording[] = [];

/**
 * What the panel asks its processor, from its settings and the source's topics: each
 * of the first recording's topics, and with recordings compared, each one's twin too.
 */
function question(
  config: ThreeDConfig,
  all: readonly Topic[],
  compared: readonly ComparedRecording[],
  after: string | null,
  budget: number,
  known: Record<string, string>,
  framesKnown: string | null,
) {
  const urdf = urdfLayer(config)?.layer ?? DEFAULT_URDF;
  const topics = ownTopics(all, compared);
  const own: Record<string, object> = {};
  for (const topic of topics) {
    const kind = kindOf(topic.schemaName);
    if (!isDrawn(kind)) continue;
    const settings = config.topics?.[topic.name];
    own[topic.name] = {
      visible: topicShown(kind, settings),
      colorMode: settings?.colorMode ?? null,
      colorField: settings?.colorField ?? null,
      decayTime: settings?.decayTime ?? 0,
      ...(kind === "image" || kind === "camera_info"
        ? cameraQuestion(topic.name, kind, settings, topics)
        : {}),
    };
  }
  const asked = withTwins(own, new Set(all.map((t) => t.name)), compared);
  return {
    after,
    displayFrame: config.followTf || null,
    followMode: config.followMode ?? "follow-pose",
    budget,
    topics: asked,
    urdf: {
      visible: urdf.visible !== false,
      sourceType: urdf.sourceType ?? "topic",
      topic: urdf.topic || "/robot_description",
      url: urdf.url ?? "",
      filePath: urdf.filePath ?? "",
      displayMode: urdf.displayMode ?? "auto",
    },
    known,
    framesKnown,
  };
}

/** What the processor needs of a camera topic's settings, Foxglove's defaults filled in. */
function cameraQuestion(
  name: string,
  kind: "image" | "camera_info",
  settings: TopicConfig | undefined,
  topics: readonly Topic[],
) {
  const defaults = kind === "image" ? IMAGE_DEFAULTS : CAMERA_INFO_DEFAULTS;
  return {
    distance: settings?.distance ?? defaults.distance,
    planarProjectionFactor:
      settings?.planarProjectionFactor ?? defaults.planarProjectionFactor,
    color: settings?.color ?? defaults.color,
    ...(kind === "image"
      ? { cameraInfoTopic: cameraInfoFor(name, settings, topics) }
      : { width: settings?.width ?? CAMERA_INFO_DEFAULTS.width }),
  };
}

/** The topics the panel needs: transforms, joint states, its URDF and what it draws. */
function wantedTopics(
  config: ThreeDConfig,
  topics: readonly Topic[],
): string[] {
  const urdf = urdfLayer(config)?.layer ?? DEFAULT_URDF;
  const urdfTopic =
    urdf.visible !== false && (urdf.sourceType ?? "topic") === "topic"
      ? urdf.topic || "/robot_description"
      : null;
  // A picture shown needs its calibration, shown or not.
  const calibrations = new Set<string>();
  for (const topic of topics) {
    const settings = config.topics?.[topic.name];
    if (kindOf(topic.schemaName) !== "image") continue;
    if (!topicShown("image", settings)) continue;
    const info = cameraInfoFor(topic.name, settings, topics);
    if (info) calibrations.add(info);
  }
  return topics
    .filter((topic) => {
      const kind = kindOf(topic.schemaName);
      if (kind === "transforms" || kind === "joints") return true;
      if (kind === "description") return topic.name === urdfTopic;
      if (calibrations.has(topic.name)) return true;
      return isDrawn(kind) && topicShown(kind, config.topics?.[topic.name]);
    })
    .map((topic) => topic.name);
}

function statusOf(
  answer: ThreeDAnswer,
  frames: readonly FrameEntry[],
  meshFailures: { url: string; why: string }[],
  quietUrdf: boolean,
): Status {
  const { head } = answer;
  const problems: string[] = [];
  if (head.robot?.problem && !quietUrdf)
    problems.push(`URDF: ${head.robot.problem}`);
  for (const missing of head.missing) {
    problems.push(
      missing.topic
        ? `${missing.topic === "urdf" ? "URDF" : missing.topic} in ${missing.frame}: ${missing.why}`
        : missing.why,
    );
  }
  for (const failure of meshFailures) {
    problems.push(`Mesh ${failure.url}: ${failure.why}`);
  }
  for (const topic of head.topics) {
    for (const problem of topic.problems)
      problems.push(`${topic.topic}: ${problem}`);
  }
  for (const refused of head.transforms) {
    problems.push(
      `${refused.topic}: ${refused.count} ${refused.count === 1 ? "transform" : "transforms"} not kept: ${refused.last}`,
    );
  }
  const noTransforms = head.noTransforms === true;
  return {
    displayFrame: head.displayFrame,
    fixedFrame: head.fixedFrame,
    noTransforms,
    frames: frames.map((f) => f.name),
    problems,
    waiting: noTransforms
      ? null
      : frames.length === 0
        ? "Waiting for transforms or a message to draw"
        : head.fixedFrame === null
          ? "No display frame yet"
          : null,
  };
}

/**
 * Whether the robot's problem is left unsaid: the URDF is read from the default topic
 * and the source offers no such topic, so there is no robot to miss, as on a source that
 * only publishes poses or scans. A topic the person named is still reported.
 */
function urdfIsQuiet(config: ThreeDConfig, topics: readonly Topic[]): boolean {
  const urdf = urdfLayer(config)?.layer ?? DEFAULT_URDF;
  if ((urdf.sourceType ?? "topic") !== "topic") return false;
  const name = urdf.topic || "/robot_description";
  if (name !== DEFAULT_URDF.topic) return false;
  return !topics.some((topic) => topic.name === name);
}

/** The 3D panel: the robot, its scans, clouds and markers, placed by its transforms. */
export default function ThreeDPanel({ context }: PanelProps<ThreeDConfig>) {
  const { config, setConfig, data, source, act } = context;
  const compared = source.compared ?? NONE_COMPARED;
  const comparedRef = useRef(compared);
  comparedRef.current = compared;
  /** Every topic offered, the compared recordings' among them. */
  const allTopics = context.topics;
  /** The first recording's topics: those the settings list. */
  const topics = useMemo(
    () => ownTopics(allTopics, compared),
    [allTopics, compared],
  );
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const rendererRef = useRef<ThreeDRenderer | null>(null);
  const configRef = useRef(config);
  configRef.current = config;
  const topicsRef = useRef(allTopics);
  topicsRef.current = allTopics;
  const orbitRef = useRef<Orbit>(orbitOf(config.cameraState));
  const dirtyRef = useRef(true);
  /** Asks for a drawing at once, for settings just changed; set by the ask loop. */
  const askNowRef = useRef<() => void>(() => {});
  const [status, setStatus] = useState<Status | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const statusKeyRef = useRef("");
  const [tool, setTool] = useState<ClickTool | null>(null);
  const toolRef = useRef<ClickTool | null>(null);
  toolRef.current = tool;
  /** Points the tool has placed, in the display frame; changes only on clicks. */
  const [placed, setPlaced] = useState<Vec3[]>([]);
  const placedRef = useRef<Vec3[]>([]);
  placedRef.current = placed;
  const hoverRef = useRef<Vec3 | null>(null);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const measureRef = useRef<HTMLDListElement>(null);
  const publish = publishOf(config.publish);
  const publishRef = useRef(publish);
  publishRef.current = publish;

  const report = useCallback((next: Status) => {
    const key = JSON.stringify(next);
    if (key === statusKeyRef.current) return;
    statusKeyRef.current = key;
    setStatus(next);
  }, []);

  // The renderer, made once, drawing only when something changed.
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const renderer = new ThreeDRenderer(
      canvas,
      async (url) => {
        const reply = await data.ask("three_d", { asset: url });
        if (!(reply instanceof ArrayBuffer)) {
          throw new Error("the processor did not answer with the file");
        }
        return reply;
      },
      () => {
        dirtyRef.current = true;
      },
    );
    rendererRef.current = renderer;
    renderer.setOrbit(orbitRef.current);
    renderer.setConfig(configRef.current);
    let frame = 0;
    const draw = () => {
      if (renderer.resize()) dirtyRef.current = true;
      if (dirtyRef.current) {
        dirtyRef.current = false;
        const started = performance.now();
        renderer.render();
        if (measuring())
          performance.measure("three-d:render", {
            start: started,
            end: performance.now(),
          });
      }
      frame = requestAnimationFrame(draw);
    };
    frame = requestAnimationFrame(draw);
    // A video export copies the canvas, whose buffer is not kept once shown.
    const stopRedraws = redrawsWith(canvas, () => renderer.render());
    return () => {
      stopRedraws();
      cancelAnimationFrame(frame);
      renderer.dispose();
      rendererRef.current = null;
    };
  }, [data]);

  // Asking for drawings: one waiting for a change at a time, and one at once whenever
  // the settings change. A late answer to an older question is dropped.
  useEffect(() => {
    let alive = true;
    let seq: string | null = null;
    let asked = 0;
    let applied = 0;
    // The view's pixels, as a power of two, so a panel resized a little does not change
    // the budget, which would send every cloud again.
    const budget = () =>
      Math.max(
        16_384,
        Math.min(
          MOST_POINTS,
          2 ** Math.floor(Math.log2(rendererRef.current?.pixels || 262_144)),
        ),
      );
    const ask = async (fresh: boolean): Promise<void> => {
      const number = ++asked;
      const body = question(
        configRef.current,
        topicsRef.current,
        comparedRef.current,
        fresh ? null : seq,
        budget(),
        rendererRef.current?.known() ?? {},
        rendererRef.current?.framesKnown() ?? null,
      );
      try {
        const reply = await data.ask("three_d", body);
        if (!alive || number < applied) return;
        if (!(reply instanceof ArrayBuffer)) {
          throw new Error("the 3D processor did not answer with a drawing");
        }
        applied = number;
        const started = performance.now();
        const answer = decodeAnswer(reply);
        seq = answer.head.seq;
        const renderer = rendererRef.current;
        if (!renderer) return;
        renderer.apply(answer, configRef.current);
        dirtyRef.current = true;
        if (measuring())
          performance.measure("three-d:apply", {
            start: started,
            end: performance.now(),
            detail: { bytes: reply.byteLength },
          });
        report(
          statusOf(
            answer,
            renderer.frameList(),
            renderer.meshFailures(),
            urdfIsQuiet(configRef.current, topicsRef.current),
          ),
        );
        setProblem(null);
      } catch (error) {
        if (!alive) return;
        setProblem(error instanceof Error ? error.message : String(error));
        await new Promise((resolve) => setTimeout(resolve, 1000));
      }
    };
    askNowRef.current = () => {
      void ask(true);
    };
    (async () => {
      while (alive) {
        await ask(false);
        await new Promise((resolve) => requestAnimationFrame(resolve));
      }
    })();
    return () => {
      alive = false;
      askNowRef.current = () => {};
    };
  }, [data, report]);

  // New settings: drawn again from the last answer at once, and asked for afresh.
  useEffect(() => {
    rendererRef.current?.setConfig(config);
    dirtyRef.current = true;
    askNowRef.current();
  }, [config]);

  // The camera, when the settings move it: a layout opened, an undo.
  const cameraKey = JSON.stringify(config.cameraState ?? null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: keyed by the camera's value
  useEffect(() => {
    orbitRef.current = orbitOf(configRef.current.cameraState);
    rendererRef.current?.setOrbit(orbitRef.current);
    dirtyRef.current = true;
  }, [cameraKey]);

  // Another source: its meshes may differ under the same names.
  // biome-ignore lint/correctness/useExhaustiveDependencies: forgets when the source changes
  useEffect(() => {
    rendererRef.current?.forgetMeshes();
    rendererRef.current?.forgetAll();
  }, [source.name]);

  // What the panel needs from the source.
  const wanted = useMemo(
    () => wantedWithTwins(wantedTopics(config, topics), allTopics, compared),
    [config, topics, allTopics, compared],
  );
  const wantedKey = wanted.join("\n");
  // biome-ignore lint/correctness/useExhaustiveDependencies: keyed by the list's value
  useEffect(() => {
    data.want(wanted);
  }, [data, wantedKey]);
  useEffect(() => () => data.want([]), [data]);

  // Each drawable topic offered gets its own settings, so the settings list it.
  useEffect(() => {
    const kept = config.topics ?? {};
    const added = topics.filter(
      (t) => isDrawn(kindOf(t.schemaName)) && !(t.name in kept),
    );
    if (added.length === 0) return;
    setConfig((now) => ({
      ...now,
      topics: {
        ...(now.topics ?? {}),
        ...Object.fromEntries(
          added.map((t) => {
            const kind = kindOf(t.schemaName);
            if (startsHidden(kind)) {
              // Foxglove writes the calibration it chose into a picture's settings.
              const info =
                kind === "image"
                  ? cameraInfoFor(t.name, undefined, topics)
                  : null;
              return [
                t.name,
                info
                  ? { visible: false, cameraInfoTopic: info }
                  : { visible: false },
              ];
            }
            return [
              t.name,
              hasPoints(kind)
                ? { visible: true, pointSize: DEFAULT_POINT_SIZE }
                : { visible: true },
            ];
          }),
        ),
      },
    }));
  }, [topics, config.topics, setConfig]);

  // The click tools: marks drawn by the renderer, numbers written straight into the
  // readout, so moving the pointer renders no React.
  const showMarks = useCallback(() => {
    const renderer = rendererRef.current;
    if (!renderer) return;
    const current = toolRef.current;
    const points = [...placedRef.current];
    const hover = hoverRef.current;
    const want = current === "measure" ? 2 : clicksFor(publishRef.current.type);
    if (current && hover && points.length < want) points.push(hover);
    renderer.setMarks(
      current === null && points.length === 0
        ? null
        : {
            points,
            kind:
              current === "publish" && publishRef.current.type !== "point"
                ? "pose"
                : current === "publish"
                  ? "point"
                  : "measure",
          },
    );
    const list = measureRef.current;
    if (list && points.length >= 2) {
      const m = measured(points[0], points[1]);
      for (const name of ["distance", "x", "y", "z"] as const) {
        const cell = list.querySelector(`[data-value="${name}"]`);
        if (cell) cell.textContent = metres(m[name]);
      }
    }
    dirtyRef.current = true;
  }, []);

  const chooseTool = useCallback(
    (next: ClickTool | null) => {
      setTool(next);
      toolRef.current = next;
      setPlaced([]);
      placedRef.current = [];
      hoverRef.current = null;
      if (next) setOutcome(null);
      showMarks();
    },
    [showMarks],
  );

  const pointAt = (event: { clientX: number; clientY: number }) => {
    const canvas = canvasRef.current;
    const renderer = rendererRef.current;
    if (!canvas || !renderer) return null;
    const box = canvas.getBoundingClientRect();
    return renderer.pickGround(
      (event.clientX - box.left) / box.width,
      (event.clientY - box.top) / box.height,
    );
  };

  const sendClick = async (first: Vec3, second: Vec3 | null) => {
    const settings = publishRef.current;
    const frame = status?.displayFrame;
    if (!context.act) {
      setOutcome({ ok: false, text: "This source cannot publish" });
      return;
    }
    if (!frame) {
      setOutcome({
        ok: false,
        text: "There is no display frame to publish in",
      });
      return;
    }
    const made = publication(settings, frame, Date.now(), first, second);
    try {
      await context.act.publish(
        made.topic,
        schemaFor(made.type, topicsRef.current),
        made.message,
      );
      const what =
        settings.type === "point"
          ? "a point"
          : settings.type === "pose"
            ? "a pose"
            : "a pose estimate";
      setOutcome({ ok: true, text: `Published ${what} on \`${made.topic}\`` });
    } catch (error) {
      setOutcome({
        ok: false,
        text: error instanceof Error ? error.message : String(error),
      });
    }
  };

  const click = (event: { clientX: number; clientY: number }) => {
    const current = toolRef.current;
    const point = pointAt(event);
    if (!current || !point) return;
    const before =
      current === "measure" && placedRef.current.length >= 2
        ? []
        : placedRef.current;
    const points = [...before, point];
    const want = current === "measure" ? 2 : clicksFor(publishRef.current.type);
    if (current === "publish" && points.length >= want) {
      void sendClick(points[0], points[1] ?? null);
      // Done, as Foxglove's tool is after one publish.
      chooseTool(null);
      return;
    }
    hoverRef.current = null;
    placedRef.current = points;
    setPlaced(points);
    showMarks();
  };

  // The topic a click publishes on, advertised while the panel is here, as Foxglove
  // advertises it: a publisher made only at the first click can lose that message
  // while ROS's discovery finds its subscribers. Only the chosen type's topic, so a
  // panel never clicked makes one publisher, not three.
  const clickTopic =
    publish.type === "point"
      ? publish.pointTopic
      : publish.type === "pose"
        ? publish.poseTopic
        : publish.poseEstimateTopic;
  const clickSchema = act
    ? schemaFor(
        publish.type === "point"
          ? "PointStamped"
          : publish.type === "pose"
            ? "PoseStamped"
            : "PoseWithCovarianceStamped",
        topics,
      )
    : null;
  useEffect(() => {
    if (!act || !clickSchema) return;
    void act.advertise(clickTopic, clickSchema).catch(() => {});
    return () => {
      void act.unadvertise(clickTopic).catch(() => {});
    };
  }, [act, clickTopic, clickSchema]);

  // Moving the view.
  const keepTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const moveView = useCallback(
    (change: (orbit: Orbit) => Orbit) => {
      orbitRef.current = change(orbitRef.current);
      rendererRef.current?.setOrbit(orbitRef.current);
      dirtyRef.current = true;
      if (keepTimer.current) clearTimeout(keepTimer.current);
      keepTimer.current = setTimeout(() => {
        setConfig((now) => ({
          ...now,
          cameraState: cameraOf(orbitRef.current, now.cameraState),
        }));
      }, KEEP_CAMERA_MS);
    },
    [setConfig],
  );
  useEffect(
    () => () => {
      if (keepTimer.current) clearTimeout(keepTimer.current);
    },
    [],
  );

  const drag = useRef<{
    x: number;
    y: number;
    pan: boolean;
    from: { x: number; y: number; button: number };
  } | null>(null);
  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.target !== canvasRef.current) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = {
      x: event.clientX,
      y: event.clientY,
      pan: event.button !== 0 || event.shiftKey,
      from: { x: event.clientX, y: event.clientY, button: event.button },
    };
    canvasRef.current?.focus();
  };
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const was = drag.current;
    if (!was) {
      if (toolRef.current && event.target === canvasRef.current) {
        hoverRef.current = pointAt(event);
        showMarks();
      }
      return;
    }
    const dx = event.clientX - was.x;
    const dy = event.clientY - was.y;
    was.x = event.clientX;
    was.y = event.clientY;
    const height = Math.max(1, canvasRef.current?.clientHeight ?? 1);
    moveView((orbit) =>
      was.pan
        ? panned(orbit, -dx / height, dy / height)
        : turned(orbit, -dx * TURN_PER_PIXEL, dy * TURN_PER_PIXEL),
    );
  };
  const onPointerUp = (event: PointerEvent<HTMLDivElement>) => {
    const was = drag.current;
    drag.current = null;
    if (
      was &&
      event.type === "pointerup" &&
      was.from.button === 0 &&
      Math.hypot(event.clientX - was.from.x, event.clientY - was.from.y) <=
        CLICK_SLOP
    )
      click(event);
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
  };
  // Wheel zoom, not passive, so the page behind does not scroll.
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const factor = Math.exp(-event.deltaY * 0.0015);
      moveView((orbit) => zoomed(orbit, factor));
    };
    canvas.addEventListener("wheel", onWheel, { passive: false });
    return () => canvas.removeEventListener("wheel", onWheel);
  }, [moveView]);
  const onKeyDown = (event: KeyboardEvent<HTMLCanvasElement>) => {
    const pressed = clickKey(event);
    if (pressed === "escape") {
      if (toolRef.current === null && placedRef.current.length === 0) return;
      event.preventDefault();
      event.stopPropagation();
      chooseTool(null);
      return;
    }
    if (pressed === "publish" && !context.act) return;
    if (pressed) {
      event.preventDefault();
      chooseTool(toolRef.current === pressed ? null : pressed);
      return;
    }
    const key = viewKey(event);
    if (!key) return;
    event.preventDefault();
    moveView((orbit) => applyKey(orbit, key, orbitOf(DEFAULT_CAMERA)));
  };

  const chooseFrame = (frame: string | null) => {
    setConfig((now) => {
      const next = { ...now };
      if (frame === null) delete next.followTf;
      else next.followTf = frame;
      return next;
    });
  };

  const shownProblems = status?.problems.slice(0, 4) ?? [];
  const moreProblems = (status?.problems.length ?? 0) - shownProblems.length;

  return (
    <div
      data-testid="three-d-panel"
      role="application"
      className="relative size-full overflow-hidden bg-white"
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onContextMenu={(event) => event.preventDefault()}
    >
      <canvas
        ref={canvasRef}
        tabIndex={0}
        aria-label="3D view: drag to turn, Shift-drag or right-drag to move, scroll to zoom, arrow keys to turn"
        onKeyDown={onKeyDown}
        className={`block size-full touch-none outline-none ${FOCUS}`}
      />

      <div className="pointer-events-none absolute inset-x-2 top-1.5 flex items-start gap-2 text-[12px] tracking-tight">
        <div className="pointer-events-auto">
          <DropdownMenu>
            <DropdownMenuTrigger
              data-testid="three-d-display-frame"
              className={`${PILL_BUTTON} gap-1.5 px-2.5 text-[12px] text-zinc-500 hover:bg-zinc-100 hover:text-zinc-800`}
              aria-label={
                status?.noTransforms
                  ? `Display frame ${status.displayFrame}, from the first message: no transforms have come`
                  : `Display frame ${status?.displayFrame ?? "not chosen yet"}`
              }
              title={
                status?.noTransforms
                  ? "No transform has come, so everything is drawn in the frame of the first message"
                  : "Display frame: what the view follows"
              }
            >
              {status?.displayFrame ? (
                <span className={`${NUMBER} text-zinc-800`}>
                  {status.displayFrame}
                </span>
              ) : (
                <span className="text-zinc-500">Display frame</span>
              )}
              {status?.noTransforms ? (
                <span className="text-zinc-400">no transforms</span>
              ) : (
                status?.fixedFrame &&
                status.fixedFrame !== status.displayFrame && (
                  <span className="text-zinc-400">in {status.fixedFrame}</span>
                )
              )}
            </DropdownMenuTrigger>
            <DropdownMenuContent
              data-testid="three-d-frames"
              className="max-h-64 w-56"
            >
              <DropdownMenuRadioGroup
                value={config.followTf ?? ""}
                onValueChange={(value: string) => chooseFrame(value || null)}
              >
                <DropdownMenuRadioItem value="" className="text-zinc-500">
                  Choose for me
                </DropdownMenuRadioItem>
                {(status?.frames.length ?? 0) > 0 && <DropdownMenuSeparator />}
                {(status?.frames ?? []).map((frame) => (
                  <DropdownMenuRadioItem
                    key={frame}
                    value={frame}
                    className={NUMBER}
                  >
                    {frame}
                  </DropdownMenuRadioItem>
                ))}
              </DropdownMenuRadioGroup>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
        <div className="flex-1" />
        <div className="pointer-events-auto flex items-center gap-1">
          <button
            type="button"
            data-testid="three-d-measure"
            aria-pressed={tool === "measure"}
            title="Measure the distance between two points on the ground (M)"
            onClick={() => chooseTool(tool === "measure" ? null : "measure")}
            className={`${PILL_BUTTON} px-2.5 text-[12px] ${
              tool === "measure"
                ? "bg-indigo-50 text-indigo-700"
                : "text-zinc-500 hover:bg-zinc-100 hover:text-zinc-800"
            }`}
          >
            Measure
          </button>
          {act && (
            <div className="flex items-center">
              <button
                type="button"
                data-testid="three-d-publish"
                aria-pressed={tool === "publish"}
                title={`${PUBLISH_LABELS[publish.type]} on ${
                  publish.type === "point"
                    ? publish.pointTopic
                    : publish.type === "pose"
                      ? publish.poseTopic
                      : publish.poseEstimateTopic
                } by clicking the ground (P)`}
                onClick={() =>
                  chooseTool(tool === "publish" ? null : "publish")
                }
                className={`${PILL_BUTTON} rounded-r-none pr-1.5 pl-2.5 text-[12px] ${
                  tool === "publish"
                    ? "bg-indigo-50 text-indigo-700"
                    : "text-zinc-500 hover:bg-zinc-100 hover:text-zinc-800"
                }`}
              >
                {PUBLISH_LABELS[publish.type]}
              </button>
              <DropdownMenu>
                <DropdownMenuTrigger
                  data-testid="three-d-publish-type"
                  aria-label="What a click publishes"
                  className={`${PILL_BUTTON} rounded-l-none pr-2 pl-1 text-[12px] ${
                    tool === "publish"
                      ? "bg-indigo-50 text-indigo-700"
                      : "text-zinc-400 hover:bg-zinc-100 hover:text-zinc-800"
                  }`}
                >
                  ▾
                </DropdownMenuTrigger>
                <DropdownMenuContent className="w-48">
                  <DropdownMenuRadioGroup
                    value={publish.type}
                    onValueChange={(value: string) => {
                      setConfig((now) => ({
                        ...now,
                        publish: {
                          ...(now.publish ?? {}),
                          type: value as PublishType,
                        },
                      }));
                      publishRef.current = {
                        ...publishRef.current,
                        type: value as PublishType,
                      };
                      chooseTool("publish");
                    }}
                  >
                    {(Object.keys(PUBLISH_LABELS) as PublishType[]).map(
                      (type) => (
                        <DropdownMenuRadioItem key={type} value={type}>
                          {PUBLISH_LABELS[type]}
                        </DropdownMenuRadioItem>
                      ),
                    )}
                  </DropdownMenuRadioGroup>
                </DropdownMenuContent>
              </DropdownMenu>
            </div>
          )}
        </div>
      </div>

      {(tool || placed.length >= 2 || outcome) && (
        <div
          data-testid="three-d-tool"
          className={`pointer-events-none absolute top-11 right-2 flex w-56 flex-col gap-1 rounded-2xl bg-white/95 px-3 py-2.5 text-[12px] tracking-tight ${FLOATING}`}
        >
          {tool && (
            <p data-testid="three-d-tool-hint" className="text-zinc-500">
              {toolHint(tool, publish.type, placed.length)}
              <span className="text-zinc-400"> · Esc to stop</span>
            </p>
          )}
          {tool === "measure" || (tool === null && placed.length >= 2) ? (
            <dl
              ref={measureRef}
              data-testid="three-d-measurement"
              hidden={placed.length === 0}
              className="grid grid-cols-[auto_1fr_auto] gap-x-2"
            >
              {(["distance", "x", "y", "z"] as const).map((name) => (
                <div key={name} className="contents">
                  <dt className="text-zinc-500">{name}</dt>
                  <dd
                    data-value={name}
                    className={`text-right text-zinc-900 ${NUMBER}`}
                  />
                  <dd className="text-zinc-500">m</dd>
                </div>
              ))}
            </dl>
          ) : null}
          {outcome && (
            <p
              data-testid="three-d-published"
              data-ok={outcome.ok}
              className={outcome.ok ? "text-zinc-500" : "text-zinc-700"}
            >
              <InlineCode>{outcome.text}</InlineCode>
            </p>
          )}
        </div>
      )}

      {(status?.waiting || problem) && (
        <p
          data-testid="three-d-waiting"
          className="pointer-events-none absolute inset-0 grid place-items-center px-6 text-center text-[13px] text-pretty text-zinc-500"
        >
          <InlineCode>{problem ?? status?.waiting ?? ""}</InlineCode>
        </p>
      )}

      {shownProblems.length > 0 && (
        <ul
          data-testid="three-d-problems"
          className="pointer-events-none absolute inset-x-2 bottom-1.5 flex flex-col gap-0.5 text-[12px] tracking-tight text-pretty text-zinc-500"
        >
          {shownProblems.map((line) => (
            <li key={line} className="truncate" title={line}>
              <InlineCode>{line}</InlineCode>
            </li>
          ))}
          {moreProblems > 0 && (
            <li className="text-zinc-400">
              {moreProblems} more {moreProblems === 1 ? "problem" : "problems"}
            </li>
          )}
        </ul>
      )}
    </div>
  );
}
