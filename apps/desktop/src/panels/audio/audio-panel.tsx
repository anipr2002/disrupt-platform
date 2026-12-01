"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import { PathStart } from "@/components/live/path-field";
import { InlineCode } from "@/components/ui/inline-code";
import { MorphLabel } from "@/components/ui/morph-label";
import { NUMBER, PILL_BUTTON } from "@/components/ui/styles";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import type { PanelProps } from "../context";
import {
  AUDIO_SCHEMAS,
  type AudioConfig,
  describeSound,
  readAudio,
  SpeedMeter,
  volumeOf,
  windowOf,
} from "./audio";
import { AudioPlayer } from "./player";

/** How long to wait before asking again after the engine could not answer. */
const RETRY_MS = 1000;

/** What the panel says, which changes only when the sound's shape or problems do. */
interface Said {
  sound: string | null;
  problems: string[];
  messages: number;
}

/** Draws each column's smallest and largest sample as a line about the middle. */
function drawWave(
  canvas: HTMLCanvasElement,
  wave: Float32Array,
  colour: string,
) {
  const ratio = Math.min(window.devicePixelRatio || 1, 2);
  const width = Math.max(1, Math.round(canvas.clientWidth * ratio));
  const height = Math.max(1, Math.round(canvas.clientHeight * ratio));
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }
  const g = canvas.getContext("2d");
  if (!g) return;
  g.clearRect(0, 0, width, height);
  const middle = height / 2;
  g.fillStyle = "#e4e4e7";
  g.fillRect(0, Math.floor(middle), width, Math.max(1, Math.round(ratio)));
  const columns = wave.length / 2;
  if (columns === 0) return;
  const step = width / columns;
  g.fillStyle = colour;
  for (let i = 0; i < columns; i++) {
    const lo = wave[i * 2];
    const hi = wave[i * 2 + 1];
    if (Number.isNaN(lo) || Number.isNaN(hi)) continue;
    const top = middle - hi * middle;
    const bottom = middle - lo * middle;
    g.fillRect(i * step, top, Math.max(1, step), Math.max(ratio, bottom - top));
  }
}

/** The Audio panel: a topic of raw audio, heard in step with the moment and drawn. */
export default function AudioPanel({ context }: PanelProps<AudioConfig>) {
  const { config, setConfig, data, moment, topics } = context;
  const topic = config.topic ?? "";
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const playerRef = useRef<AudioPlayer | null>(null);
  const [said, setSaid] = useState<Said | null>(null);
  const saidKeyRef = useRef("");
  const [hearing, setHearing] = useState(false);
  const configRef = useRef(config);
  configRef.current = config;

  // The player, made once; it makes its audio context only when asked to sound.
  useEffect(() => {
    const player = new AudioPlayer();
    playerRef.current = player;
    return () => {
      player.close();
      playerRef.current = null;
    };
  }, []);

  useEffect(() => {
    playerRef.current?.setVolume(volumeOf(config));
  }, [config]);

  // A seek, a pause or a play: what was scheduled no longer fits.
  const meter = useMemo(() => new SpeedMeter(), []);
  useEffect(
    () =>
      moment.subscribe(() => {
        playerRef.current?.stop();
        meter.reset();
      }),
    [moment, meter],
  );
  useEffect(() => {
    let frame = 0;
    const tick = () => {
      meter.read(performance.now(), moment.now(), moment.live());
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [moment, meter]);

  useEffect(() => {
    data.want(topic ? [topic] : []);
  }, [data, topic]);
  useEffect(() => () => data.want([]), [data]);

  // Asking for sound: one question waiting for newer audio at a time.
  useEffect(() => {
    if (!topic) return;
    let alive = true;
    let after: string | null = null;
    let restarts: number | null = null;
    (async () => {
      while (alive) {
        try {
          const canvas = canvasRef.current;
          const reply = await data.ask("audio", {
            topic,
            after,
            width: Math.max(1, Math.round(canvas?.clientWidth ?? 300)),
            windowSeconds: windowOf(configRef.current),
          });
          if (!alive) return;
          if (!(reply instanceof ArrayBuffer))
            throw new Error("the audio processor did not answer with sound");
          const answer = readAudio(reply);
          const player = playerRef.current;
          if (restarts !== null && answer.head.restarts !== restarts)
            player?.stop();
          restarts = answer.head.restarts;
          after = answer.head.seq;
          const now = moment.now();
          const speed = meter.read(performance.now(), now, moment.live());
          if (player && now !== null)
            for (const chunk of answer.chunks) player.play(chunk, now, speed);
          if (canvas)
            drawWave(
              canvas,
              answer.wave,
              configRef.current.color || SERIES_COLORS[0],
            );
          const next: Said = {
            sound: describeSound(answer.head),
            problems: answer.head.problems,
            messages: answer.head.messages,
          };
          const key = JSON.stringify([
            next.sound,
            next.problems,
            next.messages > 0,
          ]);
          if (key !== saidKeyRef.current) {
            saidKeyRef.current = key;
            setSaid(next);
          }
        } catch (error) {
          if (!alive) return;
          const text = error instanceof Error ? error.message : String(error);
          saidKeyRef.current = "";
          setSaid({ sound: null, problems: [text], messages: 0 });
          await new Promise((resolve) => setTimeout(resolve, RETRY_MS));
        }
      }
    })();
    return () => {
      alive = false;
      playerRef.current?.stop();
    };
  }, [data, topic, moment, meter]);

  const choices = useMemo(
    () =>
      topic === ""
        ? topics.filter((t) => AUDIO_SCHEMAS.includes(t.schemaName))
        : [],
    [topic, topics],
  );

  if (topic === "") {
    return (
      <PathStart
        words={
          choices.length > 0
            ? "Choose a topic of sound."
            : "The source has no topics of raw audio."
        }
        wants="topic"
        topics={topics}
        choices={choices.map((c) => ({ text: c.name, detail: c.schemaName }))}
        placeholder="/audio"
        most={12}
        stepTestId="audio-choose-topic"
        onCommit={(next) => setConfig((now) => ({ ...now, topic: next }))}
      />
    );
  }

  const muted = config.mute === true;
  const turnOn = async () => {
    await playerRef.current?.start();
    setHearing(playerRef.current?.running ?? false);
  };

  return (
    <div data-testid="audio-panel" className="flex size-full flex-col">
      <div className="flex h-9 shrink-0 items-center gap-2 px-2 text-[12px] tracking-tight">
        {hearing ? (
          <button
            type="button"
            data-testid="audio-mute"
            aria-pressed={muted}
            onClick={() => setConfig((now) => ({ ...now, mute: !muted }))}
            className={`${PILL_BUTTON} px-2.5 text-[12px] ${
              muted
                ? "bg-zinc-100 text-zinc-800"
                : "text-zinc-500 hover:bg-zinc-100 hover:text-zinc-800"
            }`}
          >
            <MorphLabel>{muted ? "Unmute" : "Mute"}</MorphLabel>
          </button>
        ) : (
          <button
            type="button"
            data-testid="audio-start"
            onClick={() => void turnOn()}
            className={`${PILL_BUTTON} bg-indigo-50 px-2.5 text-[12px] text-indigo-700 hover:bg-indigo-100`}
          >
            Turn sound on
          </button>
        )}
        <span
          data-testid="audio-sound"
          className={`truncate text-zinc-500 ${said?.sound ? NUMBER : ""}`}
        >
          {said?.sound ??
            (said && said.messages === 0 ? "Nothing has come yet" : "")}
        </span>
      </div>
      <canvas
        ref={canvasRef}
        data-testid="audio-wave"
        className="min-h-0 w-full flex-1"
      />
      {said && said.problems.length > 0 && (
        <ul
          data-testid="audio-problems"
          className="shrink-0 px-2 pb-1.5 text-[12px] tracking-tight text-pretty text-zinc-500"
        >
          {said.problems.map((line) => (
            <li key={line}>
              <InlineCode>{line}</InlineCode>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
