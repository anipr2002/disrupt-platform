"use client";

import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import { MorphLabel } from "@/components/ui/morph-label";
import { SourceMark } from "@/components/ui/source-mark";
import {
  distroTitle,
  LAUNCH_PACKAGE,
  type LaunchGroup,
  type LaunchKind,
  type LaunchStatus,
  type LaunchWay,
  launchGroups,
  launchSummary,
  wayLine,
} from "@/lib/live/launch";
import { launchMark } from "@/lib/workbench/marks";
import { ArrowDown2Icon } from "../icons/bulk/arrow-down-2";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../ui/select";
import { FOCUS, NUMBER } from "../ui/styles";
import { SECONDARY } from "../workbench/connect-form";
import { CopyLine } from "../workbench/copy-line";

const TEXT_BUTTON = `rounded text-zinc-500 underline decoration-zinc-300 underline-offset-2 hover:text-zinc-900 hover:decoration-zinc-500 ${FOCUS}`;

/**
 * Every way to start the bridge chosen above, for a person with ROS somewhere and no
 * bridge running: each ROS installed here, each Docker context's containers running
 * ROS (a bridge goes beside one, on its network) and a new container of a chosen
 * distribution, on this computer's Docker or a robot's reached over `ssh://`. Each way
 * that cannot says why, with the command that would let it. Once a bridge started from
 * here listens, the engine has connected to it and its page opens.
 */
export function StartBridge({
  kind,
  launch,
  onStart,
  onStop,
  onLookAgain,
  onStarted,
}: {
  kind: LaunchKind;
  launch: LaunchStatus | null;
  onStart: (kind: LaunchKind, way: string, distro?: string) => Promise<void>;
  onStop: () => Promise<void>;
  onLookAgain?: () => Promise<void>;
  onStarted?: () => void;
}) {
  const [problem, setProblem] = useState<string | null>(null);
  // Whether a start pressed here is still waiting to listen, so its page opens once.
  const asked = useRef(false);
  const mineNow = launch?.kind === kind;
  useEffect(() => {
    if (!asked.current || !mineNow) return;
    if (launch?.state === "running") {
      asked.current = false;
      onStarted?.();
    } else if (launch?.state === "failed" || launch?.state === "idle") {
      asked.current = false;
    }
  }, [launch?.state, mineNow, onStarted]);

  // A bridge started here, while it builds, starts, runs or has just failed, keeps
  // its ways open so its state and Stop are in view.
  const busy = mineNow && launch?.state !== "idle";
  const [open, setOpen] = useState(false);
  // and they stay open once it stops, for starting it again.
  useEffect(() => {
    if (busy) setOpen(true);
  }, [busy]);
  const shown = open || busy;

  const groups = launchGroups(launch, kind);
  if (!launch || groups.length === 0) return null;
  const act = (way: LaunchWay, action: string, distro: string | null) => {
    setProblem(null);
    const stopping = action === "Stop";
    if (!stopping) asked.current = true;
    (stopping ? onStop() : onStart(kind, way.id, distro ?? undefined)).catch(
      (error: unknown) => {
        asked.current = false;
        setProblem(error instanceof Error ? error.message : String(error));
      },
    );
  };
  const asking =
    launch.looking && !groups.some((g) => g.id.startsWith("docker:"));
  const running = busy && launch.state === "running";
  return (
    <section
      data-testid="start-bridge"
      data-open={shown}
      aria-labelledby="start-bridge-title"
      className="mt-8 rounded-2xl bg-zinc-50"
    >
      <div className="flex items-center gap-3 px-4 py-3">
        <button
          type="button"
          data-testid="start-bridge-toggle"
          aria-expanded={shown}
          aria-controls="start-bridge-ways"
          disabled={busy}
          onClick={() => setOpen((was) => !was)}
          className={`group -mx-1 flex min-w-0 flex-1 items-center gap-3 rounded-lg px-1 text-left disabled:cursor-default ${FOCUS}`}
        >
          <SourceMark kind={launchMark(launch, kind) ?? "ros"} size={32} />
          <span className="min-w-0 flex-1">
            <span
              id="start-bridge-title"
              className="flex items-center gap-1.5 font-medium text-zinc-900"
            >
              {running && (
                <span
                  aria-hidden
                  className="size-1.5 shrink-0 rounded-full bg-indigo-500"
                />
              )}
              Start {LAUNCH_PACKAGE[kind]} yourself
            </span>
            <span
              data-testid="start-bridge-summary"
              className="block truncate text-xs text-zinc-500"
            >
              {launchSummary(launch, kind)}
            </span>
          </span>
          {!busy && (
            <ArrowDown2Icon
              aria-hidden
              className={clsx(
                "size-5 shrink-0 text-zinc-500 transition-transform duration-150 ease-out group-hover:text-zinc-800",
                shown && "rotate-180",
              )}
            />
          )}
        </button>
        {shown && onLookAgain && (
          <button
            type="button"
            data-testid="start-bridge-look"
            disabled={launch.looking}
            onClick={() => {
              setProblem(null);
              onLookAgain().catch((error: unknown) =>
                setProblem(
                  error instanceof Error ? error.message : String(error),
                ),
              );
            }}
            className={`${TEXT_BUTTON} shrink-0 text-xs disabled:no-underline`}
          >
            <MorphLabel>{launch.looking ? "Looking" : "Look again"}</MorphLabel>
          </button>
        )}
      </div>
      {shown && (
        <div
          id="start-bridge-ways"
          className="divide-y divide-zinc-200/70 border-t border-zinc-200/70 px-4"
        >
          {groups.map((group) => (
            <WayGroup
              key={group.id}
              group={group}
              kind={kind}
              launch={launch}
              onAct={act}
            />
          ))}
          {asking && (
            <p className="py-3 text-xs text-zinc-500">
              Asking Docker what it runs
            </p>
          )}
        </div>
      )}
      {problem && (
        <p role="alert" className="px-4 pb-3 text-xs text-red-600">
          {problem}
        </p>
      )}
    </section>
  );
}

function WayGroup({
  group,
  kind,
  launch,
  onAct,
}: {
  group: LaunchGroup;
  kind: LaunchKind;
  launch: LaunchStatus;
  onAct: (way: LaunchWay, action: string, distro: string | null) => void;
}) {
  return (
    <div data-testid="launch-group" data-group={group.id} className="py-3">
      <p className="flex min-w-0 items-center gap-2 truncate text-xs text-zinc-500">
        <SourceMark
          kind={group.id.startsWith("docker:") ? "docker" : "ros"}
          size={20}
        />
        <span className="font-medium text-zinc-600">{group.title}</span>
        {group.detail && <span>{` · ${group.detail}`}</span>}
      </p>
      {group.problem && (
        <p
          data-testid="launch-group-problem"
          className="mt-1 text-xs text-pretty text-zinc-500"
        >
          {group.problem}
        </p>
      )}
      {group.ways.length > 0 && (
        <ul aria-label={group.title} className="mt-1 flex flex-col">
          {group.ways.map((way) => (
            <WayRow
              key={way.id}
              way={way}
              kind={kind}
              launch={launch}
              onAct={onAct}
            />
          ))}
        </ul>
      )}
    </div>
  );
}

function WayRow({
  way,
  kind,
  launch,
  onAct,
}: {
  way: LaunchWay;
  kind: LaunchKind;
  launch: LaunchStatus;
  onAct: (way: LaunchWay, action: string, distro: string | null) => void;
}) {
  const [distro, setDistro] = useState<string | null>(way.distros[0] ?? null);
  const [output, setOutput] = useState(false);
  const line = wayLine(launch, kind, way, distro);
  const running = line.mine && launch.state === "running";
  // What a bridge since stopped printed is not this one's.
  const log = line.mine ? launch.log : [];
  // The distribution stays chosen while its bridge runs, and for trying again.
  const choosable =
    way.distros.length > 1 && !(line.mine && launch.state !== "failed");
  return (
    <li
      data-testid="launch-way"
      data-way={way.id}
      data-state={line.mine ? launch.state : "idle"}
      className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 py-1.5"
    >
      <div className="min-w-0">
        <p className="flex min-w-0 items-center gap-1.5">
          {running && (
            <span
              aria-hidden
              className="size-1.5 shrink-0 rounded-full bg-indigo-500"
            />
          )}
          <span
            className={clsx(
              "truncate text-sm",
              way.cannot ? "text-zinc-500" : "text-zinc-900",
            )}
          >
            {way.title}
          </span>
        </p>
        <p className="truncate text-xs text-zinc-500">{way.detail}</p>
        {line.words && (
          <p
            data-testid="launch-way-words"
            className={clsx(
              "mt-0.5 text-xs text-pretty",
              line.wrong ? "text-red-600" : "text-zinc-500",
            )}
          >
            {line.words}
            {log.length > 0 && (
              <>
                {" "}
                <button
                  type="button"
                  aria-expanded={output}
                  onClick={() => setOutput((shown) => !shown)}
                  className={TEXT_BUTTON}
                >
                  {output ? "Hide its output" : "Show its output"}
                </button>
              </>
            )}
          </p>
        )}
        {way.install && (
          <CopyLine
            line={way.install}
            label={`Copy the command that installs ${LAUNCH_PACKAGE[kind]}`}
          />
        )}
        {output && log.length > 0 && (
          <pre
            data-testid="launch-way-output"
            className={`mt-2 max-h-48 overflow-auto rounded-xl bg-white px-3 py-2 text-xs leading-5 whitespace-pre-wrap break-all text-zinc-600 ${NUMBER}`}
          >
            {log.join("\n")}
          </pre>
        )}
      </div>
      {line.action && (
        <div className="flex items-center gap-2">
          {choosable && distro && (
            <div className="flex w-36">
              <Select
                value={distro}
                onValueChange={(next) => {
                  if (next) setDistro(next);
                }}
                items={way.distros.map((d) => ({
                  value: d,
                  label: distroTitle(d),
                }))}
              >
                <SelectTrigger
                  data-testid="launch-way-distro"
                  aria-label={`ROS of ${way.title.toLowerCase()}`}
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {way.distros.map((d) => (
                    <SelectItem key={d} value={d}>
                      {distroTitle(d)}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          )}
          <button
            type="button"
            data-testid="launch-way-button"
            onClick={() =>
              line.action &&
              onAct(way, line.action, way.distros.length > 1 ? distro : null)
            }
            className={clsx(SECONDARY, "shrink-0")}
          >
            <MorphLabel>{line.action}</MorphLabel>
          </button>
        </div>
      )}
    </li>
  );
}
