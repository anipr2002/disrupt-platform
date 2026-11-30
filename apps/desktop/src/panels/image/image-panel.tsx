"use client";

import { clsx } from "clsx";
import { useEffect, useMemo, useRef } from "react";
import { PathStart } from "@/components/live/path-field";
import { NUMBER } from "@/components/ui/styles";
import { clockText } from "@/lib/live/topics";
import type { PanelProps } from "../context";
import {
  colorsOf,
  type ImageConfig,
  type Picture,
  pictureTopics,
  placement,
  readPicture,
  rotationOf,
  topicOf,
} from "./image";
import { formatName, isVideo, readFrames } from "./video";
import { canDecodeVideo, VideoPlayer } from "./video-player";

/** How long to wait before asking again after the engine could not answer. */
const RETRY_MS = 1000;
/** How often a panel not on screen looks whether it is shown again. */
const HIDDEN_LOOK_MS = 250;
/** The widest or tallest box the processor draws into. */
const MOST_SIDE = 8192;

const utcOffsetMinutes = () => -new Date().getTimezoneOffset();

/** Whether `element` is on screen: not in a tab that is not shown. */
function onScreen(element: HTMLElement): boolean {
  return typeof element.checkVisibility === "function"
    ? element.checkVisibility({ visibilityProperty: true })
    : element.getClientRects().length > 0;
}

/**
 * Image: a topic's latest picture. Image's processor decodes it in Rust and scales it
 * to the panel's size in device pixels, never larger than the picture is; the panel
 * puts those pixels on a canvas, turned and flipped as the settings say. It asks for a
 * newer picture than the one shown, which comes as soon as one arrives, so it draws no
 * more often than the camera sends or the screen refreshes, and an unchanged picture is
 * not sent again. What it shows is written into the page, not through React.
 *
 * A topic of compressed video is played instead: its processor hands over the frames
 * from the latest keyframe, untouched, and the window's own video decoder decodes them
 * (`VideoPlayer`), the newest drawn at the size shown.
 */
export default function ImagePanel({ context }: PanelProps<ImageConfig>) {
  const { config, data, setConfig } = context;
  const topic = topicOf(config);
  const mode = config.imageMode ?? {};
  const colors = useMemo(() => colorsOf(mode), [mode]);
  const colorsKey = JSON.stringify(colors);
  const rotation = rotationOf(config);
  const flipX = mode.flipHorizontal === true;
  const flipY = mode.flipVertical === true;
  const smooth = config.smooth !== false;
  const video = useMemo(
    () => isVideo(context.topics.find((t) => t.name === topic)),
    [context.topics, topic],
  );

  const areaRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const headRef = useRef<HTMLParagraphElement>(null);
  const noteRef = useRef<HTMLParagraphElement>(null);
  // Read when video starts, to say which moment its keyframe is sought before.
  const momentRef = useRef(context.moment);
  momentRef.current = context.moment;

  // biome-ignore lint/correctness/useExhaustiveDependencies: the key says when the colours changed
  useEffect(() => {
    const area = areaRef.current;
    const canvas = canvasRef.current;
    const head = headRef.current;
    const note = noteRef.current;
    if (!area || !canvas || !head || !note || topic === "" || video) return;
    const context2d = canvas.getContext("2d");
    if (!context2d) return;
    let stopped = false;
    let after: bigint | null = null;
    // Set when the size changed, so the next ask takes the picture held now.
    let refresh = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let frame = 0;
    let shown: Picture | null = null;

    const say = (words: string) => {
      if (note.textContent !== words) note.textContent = words;
      note.hidden = words === "";
    };

    /** Lays the canvas out for the picture shown, in the area as it is now. */
    const place = () => {
      if (!shown) return;
      const fit = placement(
        area.clientWidth,
        area.clientHeight,
        rotation,
        shown.fullWidth,
        shown.fullHeight,
      );
      canvas.style.width = `${fit.shownWidth}px`;
      canvas.style.height = `${fit.shownHeight}px`;
    };

    const draw = (picture: Picture) => {
      if (canvas.width !== picture.width) canvas.width = picture.width;
      if (canvas.height !== picture.height) canvas.height = picture.height;
      context2d.putImageData(
        new ImageData(picture.pixels, picture.width, picture.height),
        0,
        0,
      );
      shown = picture;
      canvas.hidden = false;
      place();
      writeHead(head, [
        `${picture.fullWidth} × ${picture.fullHeight}`,
        clockText(picture.logTimeNs, utcOffsetMinutes()),
        `${picture.bytes.toLocaleString("en-US")} bytes`,
      ]);
    };

    const resized = new ResizeObserver(() => {
      refresh = true;
      place();
    });
    resized.observe(area);

    data.want([topic]);
    const restarts = (
      data as { onRestart?: (listener: () => void) => () => void }
    ).onRestart;
    // Started over (a seek, another source): the next picture is asked afresh.
    const restarted = restarts?.call(data, () => {
      after = null;
      refresh = true;
    });

    const ask = () => {
      if (stopped) return;
      if (!onScreen(area) || area.clientWidth < 1 || area.clientHeight < 1) {
        timer = setTimeout(ask, HIDDEN_LOOK_MS);
        return;
      }
      const ratio = window.devicePixelRatio || 1;
      const turned = rotation === 90 || rotation === 270;
      const width = turned ? area.clientHeight : area.clientWidth;
      const height = turned ? area.clientWidth : area.clientHeight;
      const since = refresh ? null : after;
      refresh = false;
      data
        .ask<{ seq: string | null; problem: string | null }>("image", {
          topic,
          width: Math.min(MOST_SIDE, Math.max(1, Math.round(width * ratio))),
          height: Math.min(MOST_SIDE, Math.max(1, Math.round(height * ratio))),
          colors,
          ...(since === null ? {} : { after: since.toString() }),
        })
        .then((answer) => {
          if (stopped) return;
          if (answer instanceof ArrayBuffer) {
            const picture = readPicture(answer);
            if (picture) {
              after = picture.seq;
              draw(picture);
              say("");
            }
          } else {
            if (answer.seq !== null) after = BigInt(answer.seq);
            if (answer.problem) {
              say(`This picture cannot be shown: ${answer.problem}`);
            } else if (answer.seq === null && !shown) {
              say(`Waiting for a picture on ${topic}`);
            }
          }
          frame = requestAnimationFrame(ask);
        })
        .catch((error: unknown) => {
          if (stopped) return;
          say(error instanceof Error ? error.message : String(error));
          timer = setTimeout(ask, RETRY_MS);
        });
    };
    ask();
    return () => {
      stopped = true;
      restarted?.();
      resized.disconnect();
      if (timer) clearTimeout(timer);
      cancelAnimationFrame(frame);
    };
  }, [data, topic, colorsKey, rotation, video]);

  // Compressed video: frames from the latest keyframe, decoded here.
  useEffect(() => {
    const area = areaRef.current;
    const canvas = canvasRef.current;
    const head = headRef.current;
    const note = noteRef.current;
    if (!area || !canvas || !head || !note || topic === "" || !video) return;
    let stopped = false;
    let after: bigint | null = null;
    let own: { width: number; height: number } | null = null;

    const say = (words: string) => {
      if (note.textContent !== words) note.textContent = words;
      note.hidden = words === "";
    };
    if (!canDecodeVideo()) {
      say(
        "This window cannot decode video: its browser engine has no WebCodecs.",
      );
      return;
    }

    /** Lays the canvas out for the picture shown, in the area as it is now. */
    const fit = () => {
      if (!own) return null;
      const placed = placement(
        area.clientWidth,
        area.clientHeight,
        rotation,
        own.width,
        own.height,
      );
      canvas.style.width = `${placed.shownWidth}px`;
      canvas.style.height = `${placed.shownHeight}px`;
      return placed;
    };

    const player = new VideoPlayer(canvas, {
      size: (width, height) => {
        own = { width, height };
        const placed = fit();
        const ratio = window.devicePixelRatio || 1;
        // Drawn at the size shown, never larger than the picture is.
        return {
          width: Math.max(
            1,
            Math.min(width, Math.round((placed?.shownWidth ?? width) * ratio)),
          ),
          height: Math.max(
            1,
            Math.min(
              height,
              Math.round((placed?.shownHeight ?? height) * ratio),
            ),
          ),
        };
      },
      shown: (shown) => {
        canvas.hidden = false;
        if (!note.hidden) say("");
        writeHead(head, [
          `${shown.width} × ${shown.height}`,
          clockText(shown.logTimeNs, utcOffsetMinutes()),
          formatName(shown.codec),
          `${shown.bytes.toLocaleString("en-US")} bytes`,
        ]);
      },
      say,
    });
    // For measuring from outside: what the player counted.
    (canvas as unknown as { __video?: VideoPlayer }).__video = player;
    // In a recording the processor reads back from the keyframe before the moment
    // shown; live, the next keyframe has to come.
    const moment = momentRef.current;
    const shownNs = moment.live() ? null : moment.now();
    say(
      shownNs === null
        ? `Waiting for a keyframe on ${topic}`
        : `Finding the keyframe before ${clockText(shownNs, utcOffsetMinutes())}…`,
    );

    const resized = new ResizeObserver(() => fit());
    resized.observe(area);

    // No listening for restarts (a seek, another source): the frames after one have
    // new numbers that follow none the panel was given, so the processor's answer
    // starts over from a keyframe by itself. Resetting here would throw away frames
    // already given, since an answer made after a restart can come before it is told.
    data.want([topic]);

    const sleep = (ms: number) =>
      new Promise<void>((done) => setTimeout(done, ms));
    const loop = async () => {
      while (!stopped) {
        if (!onScreen(area) || area.clientWidth < 1 || area.clientHeight < 1) {
          await sleep(HIDDEN_LOOK_MS);
          continue;
        }
        try {
          const answer = await data.ask<{
            seq: string | null;
            waiting: string | null;
            problem: string | null;
          }>("video", {
            topic,
            ...(after === null ? {} : { after: after.toString() }),
          });
          if (stopped) return;
          if (answer instanceof ArrayBuffer) {
            const frames = readFrames(answer);
            const last = frames?.frames.at(-1);
            if (frames && last) {
              after = last.seq;
              await player.push(frames);
              await player.drained();
            }
          } else {
            if (answer.seq !== null) after = BigInt(answer.seq);
            if (answer.problem) {
              say(`This video cannot be shown: ${answer.problem}`);
            } else if (answer.waiting === "keyframe") {
              // Nothing to show for this moment: no picture from another one.
              canvas.hidden = true;
              head.textContent = "";
              say(`Waiting for a keyframe on ${topic}`);
            }
          }
        } catch (error: unknown) {
          if (stopped) return;
          say(error instanceof Error ? error.message : String(error));
          await sleep(RETRY_MS);
        }
      }
    };
    void loop();
    return () => {
      stopped = true;
      resized.disconnect();
      player.close();
    };
  }, [data, topic, rotation, video]);

  const choices = useMemo(
    () => (topic === "" ? pictureTopics(context.topics) : []),
    [topic, context.topics],
  );

  if (topic === "") {
    return (
      <PathStart
        words={
          choices.length > 0
            ? "Choose a camera."
            : "The source has no topics of pictures."
        }
        wants="topic"
        topics={context.topics}
        choices={choices.map((c) => ({ text: c.name, detail: c.schemaName }))}
        placeholder="/camera"
        most={12}
        stepTestId="image-choose-topic"
        onCommit={(next) =>
          setConfig((now) => ({
            ...now,
            imageMode: { ...now.imageMode, imageTopic: next },
          }))
        }
      />
    );
  }

  const transform = [
    "translate(-50%, -50%)",
    rotation === 0 ? "" : `rotate(${rotation}deg)`,
    flipX || flipY ? `scale(${flipX ? -1 : 1}, ${flipY ? -1 : 1})` : "",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <div data-testid="image-panel" className="flex size-full flex-col">
      <p
        ref={headRef}
        data-testid="image-head"
        title="The picture's own size, when it was logged, and the message's size"
        className={`@container h-6 shrink-0 truncate px-3 pt-1 text-[11px] text-zinc-400 ${NUMBER}`}
      />
      <div ref={areaRef} className="relative min-h-0 flex-1 overflow-hidden">
        <canvas
          ref={canvasRef}
          hidden
          data-testid="image-canvas"
          aria-label={`${video ? "Video" : "Latest picture"} on ${topic}`}
          className={clsx(
            "absolute top-1/2 left-1/2",
            !smooth && "[image-rendering:pixelated]",
          )}
          style={{ transform }}
        />
        <p
          ref={noteRef}
          data-testid="image-note"
          hidden
          className="absolute inset-x-0 top-1/2 -translate-y-1/2 px-6 text-center text-[13px] text-pretty text-zinc-500"
        />
      </div>
    </div>
  );
}

/**
 * Each part of the line over the picture shows only where the panel has room, the last
 * first to go: a narrow panel keeps the size and the time and drops the byte count.
 */
const HEAD_ROOM = ["", "", "hidden @[22rem]:inline", "hidden @[30rem]:inline"];

/** Writes the line over the picture, its parts kept as spans so each can drop out. */
function writeHead(head: HTMLElement, parts: readonly string[]): void {
  if (head.childElementCount !== parts.length) {
    head.replaceChildren(
      ...parts.map((_, i) => {
        const span = document.createElement("span");
        const room = HEAD_ROOM[Math.min(i, HEAD_ROOM.length - 1)];
        if (room) span.className = room;
        return span;
      }),
    );
  }
  parts.forEach((part, i) => {
    const text = i === 0 ? part : ` · ${part}`;
    const span = head.children[i] as HTMLElement;
    if (span.textContent !== text) span.textContent = text;
  });
}
