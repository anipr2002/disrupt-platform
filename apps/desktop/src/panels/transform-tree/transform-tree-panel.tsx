"use client";

import { useEffect, useMemo, useState } from "react";
import { NUMBER } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import {
  type Frame,
  rpyDegrees,
  TF_SCHEMAS,
  type TransformTreeConfig,
  treeOf,
} from "./tree";

const ASK_EVERY_MS = 500;

const fixed = (n: number, digits: number) =>
  (n >= 0 ? " " : "") + n.toFixed(digits);

/**
 * Every frame heard on the source's transform topics, under its parent, with where it
 * is from it (metres) and how it is turned (roll, pitch and yaw in degrees), as tf2
 * last heard them. Asked for twice a second.
 */
export default function TransformTreePanel({
  context,
}: PanelProps<TransformTreeConfig>) {
  const { data, topics } = context;
  const tfTopics = useMemo(
    () =>
      topics
        .filter((t) => TF_SCHEMAS.includes(t.schemaName))
        .map((t) => t.name)
        .sort(),
    [topics],
  );
  const key = tfTopics.join("\n");
  const [frames, setFrames] = useState<Frame[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    const asked = key === "" ? [] : key.split("\n");
    data.want(asked);
    setFrames(null);
    if (asked.length === 0) return;
    let alive = true;
    (async () => {
      while (alive) {
        try {
          const got = await data.ask<{ frames: Frame[] }>("transform_tree", {
            topics: asked,
          });
          if (!alive) return;
          if (!(got instanceof ArrayBuffer)) {
            setFrames(got.frames);
            setProblem(null);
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
  }, [data, key]);

  const placed = useMemo(() => treeOf(frames ?? []), [frames]);

  return (
    <div
      data-testid="transform-tree"
      className="flex size-full flex-col overflow-hidden text-[12px]"
    >
      {problem && (
        <p className="px-3 pt-2 text-pretty text-red-700" role="alert">
          {problem}
        </p>
      )}
      {tfTopics.length === 0 ? (
        <p className="px-3 py-2 text-[13px] text-zinc-500">
          The source has no transform topic, such as /tf.
        </p>
      ) : frames?.length === 0 ? (
        <p className="px-3 py-2 text-[13px] text-zinc-500">
          Nothing heard on {tfTopics.join(", ")} yet.
        </p>
      ) : (
        <div className="min-h-0 flex-1 overflow-auto">
          <table className="w-full border-collapse">
            <thead className="sticky top-0 bg-white">
              <tr className="text-left text-xs text-zinc-400">
                <th className="px-3 py-1 font-normal">Frame</th>
                <th className="px-3 py-1 font-normal">x, y, z (m)</th>
                <th className="px-3 py-1 font-normal">roll, pitch, yaw (°)</th>
              </tr>
            </thead>
            <tbody>
              {placed.map(({ frame, depth }) => {
                const rpy = frame.rotation ? rpyDegrees(frame.rotation) : null;
                return (
                  <tr
                    key={frame.frame}
                    data-testid="transform-row"
                    data-frame={frame.frame}
                    className="border-t border-zinc-50 align-top"
                    title={
                      frame.topic
                        ? `${frame.frame} from ${frame.parent}, on ${frame.topic}, heard ${frame.count} times`
                        : `${frame.frame}, a root`
                    }
                  >
                    <td
                      className="whitespace-nowrap py-1 pr-3 text-zinc-900"
                      style={{ paddingLeft: 12 + depth * 14 }}
                    >
                      {depth > 0 && <span className="text-zinc-300">└ </span>}
                      {frame.frame}
                    </td>
                    <td
                      className={`whitespace-pre px-3 py-1 text-zinc-700 ${NUMBER}`}
                    >
                      {frame.translation
                        ? frame.translation.map((n) => fixed(n, 3)).join(" ")
                        : ""}
                    </td>
                    <td
                      className={`whitespace-pre px-3 py-1 text-zinc-700 ${NUMBER}`}
                    >
                      {rpy ? rpy.map((n) => fixed(n, 1)).join(" ") : ""}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
