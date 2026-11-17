"use client";

import { clsx } from "clsx";
import type {
  MachineHealth,
  ModuleHealth,
  PartHealth,
} from "@/lib/datalink/client";
import {
  failingModules,
  failingParts,
  restartedModules,
  restartWords,
  sinceWords,
  whatItIs,
} from "@/lib/workbench/health";

/**
 * What viam-server says has failed on the machine, each with its reason as
 * viam-server gave it, and the modules seen restarting. Shows nothing when all is well.
 *
 * On its own, each row has a dot saying how it stands. Under a list whose names have
 * none, as on Configure, it takes a heading instead and shows a failure by its name in
 * red, so the names stay in line.
 */
export function HealthList({
  health,
  label,
  title,
  components = true,
  services = true,
  modules = true,
  className,
}: {
  health: MachineHealth | null;
  /** What the list is called, for those who cannot see it. */
  label: string;
  /** A heading shown over it; with one, the rows have no dots. */
  title?: string;
  components?: boolean;
  services?: boolean;
  modules?: boolean;
  className?: string;
}) {
  const parts = failingParts(health).filter((p) =>
    p.api.includes(":component:") ? components : services,
  );
  const failed = modules ? failingModules(health) : [];
  const restarted = modules ? restartedModules(health) : [];
  if (parts.length + failed.length + restarted.length === 0) return null;
  const dots = title === undefined;

  const list = (
    <ul
      aria-label={label}
      data-testid="failing"
      className={clsx("flex flex-col gap-2", dots && className)}
    >
      {[...parts, ...failed].map((item) => (
        <Failing key={key(item)} item={item} dots={dots} />
      ))}
      {restarted.map((module) => (
        <Row
          key={`module/${module.name}`}
          name={module.name}
          what="module"
          dot={dots ? "bg-zinc-300" : null}
          data={{ "data-restarted": module.name }}
        >
          <p className="text-xs text-zinc-500">
            {restartWords(module.restarts)}
          </p>
        </Row>
      ))}
    </ul>
  );
  if (dots) return list;
  return (
    <section className={clsx("flex flex-col gap-1", className)}>
      <h3 className="flex h-7 items-center text-xs text-zinc-500">{title}</h3>
      {list}
    </section>
  );
}

const key = (item: PartHealth | ModuleHealth) =>
  "api" in item ? `${item.api}/${item.name}` : `module/${item.name}`;

function Failing({
  item,
  dots,
}: {
  item: PartHealth | ModuleHealth;
  dots: boolean;
}) {
  const since = sinceWords(item.sinceMs);
  const tries =
    "failures" in item && item.failures > 1
      ? `failed ${item.failures} times in a row`
      : null;
  const after = [since, tries].filter(Boolean).join(", ");
  return (
    <Row
      name={item.name}
      what={whatItIs(item)}
      dot={dots ? "bg-red-500" : null}
      failed
      data={{ "data-failing": item.name }}
    >
      <p className="text-xs break-words text-red-600 select-text">
        {item.error ?? "Failed, with no reason given"}
      </p>
      {after && (
        <p className="text-xs text-zinc-400">
          {after.charAt(0).toUpperCase() + after.slice(1)}
        </p>
      )}
    </Row>
  );
}

/** A name, what it is, and what is said about it, under a dot when there is one. */
function Row({
  name,
  what,
  dot,
  failed = false,
  data,
  children,
}: {
  name: string;
  what: string;
  /** The dot's colour, or null for none. */
  dot: string | null;
  failed?: boolean;
  data: Record<string, string>;
  children: React.ReactNode;
}) {
  return (
    <li
      {...data}
      className={clsx(
        "grid gap-x-2",
        dot ? "grid-cols-[6px_minmax(0,1fr)]" : "grid-cols-[minmax(0,1fr)]",
      )}
    >
      {dot && (
        <span aria-hidden className={`mt-[7px] size-1.5 rounded-full ${dot}`} />
      )}
      <span className="flex min-w-0 items-baseline gap-2">
        <span
          className={clsx(
            "truncate font-medium tracking-tighter",
            failed && !dot ? "text-red-600" : "text-zinc-900",
          )}
        >
          {name}
        </span>
        <span className="ml-auto shrink-0 text-zinc-400">{what}</span>
      </span>
      <div className={dot ? "col-start-2" : undefined}>{children}</div>
    </li>
  );
}
