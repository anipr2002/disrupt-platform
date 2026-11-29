"use client";

import { useMemo } from "react";
import type { PanelProps } from "../context";
import type { SourceInfoConfig } from ".";
import { countWords, rowsOf } from "./rows";

const SOURCE_WORDS = {
  bridge: "Foxglove WebSocket",
  rosbridge: "rosbridge",
  file: "Recording",
  machine: "Viam machine",
} as const;

/**
 * The source and its topics: each topic's name, its schema, and how its messages are
 * written, as Foxglove's Data Source Info lists them. Needs nothing from Rust: the
 * topics come with every panel's context.
 */
export default function SourceInfoPanel({
  context,
}: PanelProps<SourceInfoConfig>) {
  const rows = useMemo(() => rowsOf(context.topics), [context.topics]);
  return (
    <div
      data-testid="source-info"
      className="flex size-full flex-col overflow-hidden text-[13px]"
    >
      <dl className="grid shrink-0 grid-cols-[auto_1fr] gap-x-4 gap-y-1 px-3 pt-2 pb-3">
        <dt className="text-zinc-500">Source</dt>
        <dd className="truncate text-zinc-900" data-testid="source-info-name">
          {context.source.name}
        </dd>
        <dt className="text-zinc-500">Kind</dt>
        <dd className="text-zinc-900">{SOURCE_WORDS[context.source.kind]}</dd>
        <dt className="text-zinc-500">Topics</dt>
        <dd className="text-zinc-900" data-testid="source-info-count">
          {countWords(rows)}
        </dd>
      </dl>
      {rows.length === 0 ? (
        <p className="px-3 text-zinc-500">The source has no topics yet.</p>
      ) : (
        <div className="min-h-0 flex-1 overflow-y-auto">
          <table className="w-full table-fixed border-collapse">
            <thead className="sticky top-0 bg-white">
              <tr className="text-left text-xs text-zinc-400">
                <th className="w-1/2 px-3 py-1 font-normal">Topic</th>
                <th className="px-3 py-1 font-normal">Schema</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => (
                <tr
                  key={row.topic}
                  data-testid="source-info-row"
                  data-topic={row.topic}
                  className="border-t border-zinc-50 align-top"
                >
                  <td
                    className="truncate px-3 py-1 text-zinc-900"
                    title={row.topic}
                  >
                    {row.topic}
                  </td>
                  <td
                    className="px-3 py-1"
                    title={`${row.schema} (${row.encoding})`}
                  >
                    <span className="block truncate text-zinc-700">
                      {row.schema}
                    </span>
                    {row.encoding && (
                      <span className="block truncate text-xs text-zinc-400">
                        {row.encoding}
                      </span>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
