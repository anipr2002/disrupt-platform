"use client";

import { clsx } from "clsx";
import { useMemo, useState } from "react";
import { PathStart } from "@/components/live/path-field";
import { FOCUS, NUMBER } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import { useValues, valueText } from "../gauge/values";
import { useResolvedPath } from "../variables";
import type { TableConfig } from ".";
import { closedWords, opens, shapeOf, sorted } from "./shape";

/** The most items of a list sent from Rust and shown. */
const MOST = 500;

/**
 * The latest value at a message path as a table: a list of messages as rows with a
 * column per field, sorted by pressing a column's name; a field that holds a message or
 * a list opens into a table of its own.
 */
export default function TablePanel({ context }: PanelProps<TableConfig>) {
  const { config, data } = context;
  const path = useResolvedPath(context.variables, config.topicPath.trim());
  const { values, problem } = useValues(data, path ? [path] : [], MOST);
  const found = values?.[0];
  const shownProblem = problem ?? found?.problem ?? null;

  return (
    <div
      data-testid="table"
      className="flex size-full flex-col overflow-hidden text-[12px]"
    >
      {!path ? (
        <PathStart
          words="Show a message, or a list in it, as a table."
          wants="any"
          data={data}
          topics={context.topics}
          onCommit={(next) =>
            context.setConfig((now) => ({ ...now, topicPath: next }))
          }
        />
      ) : shownProblem ? (
        <p className="px-3 py-2 text-[13px] text-pretty text-red-700">
          {shownProblem}
        </p>
      ) : !found?.found ? (
        <p className="px-3 py-2 text-[13px] text-zinc-500">
          {values === null || found?.log_time_ns === null
            ? `Waiting for a message on ${path}`
            : `The latest message has nothing at ${path}.`}
        </p>
      ) : (
        <div className="min-h-0 flex-1 overflow-auto">
          <ValueTable value={found.value} top />
        </div>
      )}
    </div>
  );
}

function ValueTable({ value, top = false }: { value: unknown; top?: boolean }) {
  const shape = useMemo(() => shapeOf(value), [value]);
  const [sortBy, setSortBy] = useState<string | null>(null);
  const [descending, setDescending] = useState(false);
  const [open, setOpen] = useState<Set<string>>(() => new Set());

  if (!shape) {
    return (
      <span className={`text-zinc-900 ${NUMBER}`}>{valueText(value)}</span>
    );
  }
  const rows = sorted(shape.rows, sortBy, descending);
  return (
    <div className={top ? "" : "py-1"}>
      <table className="border-collapse">
        <thead className={top ? "sticky top-0 z-10 bg-white" : ""}>
          <tr className="text-left text-xs text-zinc-400">
            {shape.columns.map((column) => (
              <th key={column} className="px-3 py-1 font-normal">
                <button
                  type="button"
                  onClick={() => {
                    if (sortBy === column) {
                      if (descending) {
                        setSortBy(null);
                        setDescending(false);
                      } else setDescending(true);
                    } else {
                      setSortBy(column);
                      setDescending(false);
                    }
                  }}
                  className={clsx(
                    "whitespace-nowrap hover:text-zinc-700",
                    sortBy === column && "text-zinc-900",
                    FOCUS,
                  )}
                >
                  {column}
                  {sortBy === column ? (descending ? " ↓" : " ↑") : ""}
                </button>
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row, r) => (
            <tr
              // biome-ignore lint/suspicious/noArrayIndexKey: rows have no identity of their own; a row is its place
              key={r}
              data-testid={top ? "table-row" : undefined}
              className="border-t border-zinc-50 align-top"
            >
              {shape.columns.map((column) => {
                const cell = row[column];
                const id = `${r}:${column}`;
                if (!opens(cell)) {
                  return (
                    <td
                      key={column}
                      className={`max-w-[28rem] truncate px-3 py-1 text-zinc-900 ${NUMBER}`}
                      title={valueText(cell)}
                    >
                      {cell === undefined ? "" : valueText(cell)}
                    </td>
                  );
                }
                const isOpen = open.has(id);
                return (
                  <td key={column} className="px-3 py-1">
                    <button
                      type="button"
                      aria-expanded={isOpen}
                      onClick={() =>
                        setOpen((was) => {
                          const next = new Set(was);
                          if (next.has(id)) next.delete(id);
                          else next.add(id);
                          return next;
                        })
                      }
                      className={`whitespace-nowrap text-zinc-500 hover:text-zinc-900 ${FOCUS}`}
                    >
                      {isOpen ? "▾" : "▸"} {closedWords(cell)}
                    </button>
                    {isOpen && <ValueTable value={cell} />}
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
      {shape.length !== null && (
        <p className="px-3 py-1 text-xs text-zinc-400">
          The first <span className={NUMBER}>{shape.rows.length}</span> of{" "}
          <span className={NUMBER}>{shape.length}</span>
        </p>
      )}
    </div>
  );
}
