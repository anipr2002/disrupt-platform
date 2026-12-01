"use client";

import { clsx } from "clsx";
import { type ComponentType, useEffect, useRef } from "react";
import type { RecordingStatus } from "@/lib/datalink/client";
import { connectedWords } from "@/lib/workbench/agents";
import { elapsedText } from "@/lib/workbench/recordings";
import { type Route, routeHash } from "@/lib/workbench/route";
import type { SidebarSection } from "@/lib/workbench/sidebar";
import { AiSquareSparkleIcon } from "../icons/bulk/ai-square-sparkle";
import { BarChartIcon } from "../icons/bulk/bar-chart";
import { BoxIcon } from "../icons/bulk/box";
import { CategoryIcon } from "../icons/bulk/category";
import { ChartActivityCircleNotificationIcon } from "../icons/bulk/chart-activity-circle-notification";
import { ClipboardIcon } from "../icons/bulk/clipboard";
import { Filter2Icon } from "../icons/bulk/filter-2";
import { GamingControllerIcon } from "../icons/bulk/gaming-controller";
import { GearSettingIcon } from "../icons/bulk/gear-setting";
import { Home2Icon } from "../icons/bulk/home-2";
import { Link1Icon } from "../icons/bulk/link-1";
import { RecordIcon } from "../icons/bulk/record";
import { FOCUS, NUMBER } from "../ui/styles";

const ICONS: Record<Route, ComponentType<{ className?: string }>> = {
  machines: Home2Icon,
  timeline: BarChartIcon,
  dashboards: CategoryIcon,
  control: GamingControllerIcon,
  tuning: Filter2Icon,
  scene: BoxIcon,
  logs: ClipboardIcon,
  configure: GearSettingIcon,
  connect: Link1Icon,
  agents: AiSquareSparkleIcon,
  recordings: RecordIcon,
  live: ChartActivityCircleNotificationIcon,
};

interface Props {
  sections: SidebarSection[];
  /** The place shown now, which the sidebar marks. */
  here: Route;
  /** How many agents are connected, for the dot beside Agents. */
  agents: number;
  /** Whether a recording is going, for the clock beside Recordings. */
  recording: RecordingStatus | null;
  /** `2 failing` beside the open machine's name, when viam-server says so. */
  failing?: string | null;
}

/** Whether a section is the open machine's, whose name may carry `failing`. */
const isMachineSection = (section: SidebarSection) =>
  section.entries.some((entry) => entry.route !== "live") &&
  section.title !== null;

/**
 * Down the left of the window, always: the home screen, the open machine's pages under
 * its name, and the app's areas. Each entry is a link to its place, so the keyboard,
 * the pointer and the browser's back button all work as they do anywhere.
 *
 * In a window narrower than 1280 px it keeps only its icons, each named in a tooltip,
 * so the data has the room: the names under the icons are known after a day's use.
 */
export function Sidebar({
  sections,
  here,
  agents,
  recording,
  failing = null,
}: Props) {
  return (
    <nav
      aria-label="Places"
      className="flex w-48 shrink-0 flex-col gap-4 overflow-y-auto px-2 pt-2 pb-4 text-[13px] shadow-[1px_0_0_rgba(0,0,0,0.06)] max-xl:w-14 max-xl:gap-2"
    >
      {sections.map((section) => (
        <section
          key={section.title ?? section.entries[0]?.route}
          aria-label={section.title ?? undefined}
        >
          {section.title && (
            <h2
              data-testid="sidebar-machine"
              title={section.title}
              className="mb-0.5 flex items-baseline gap-2 px-2 pt-1 pb-1 text-xs text-zinc-400 max-xl:mx-2 max-xl:mb-1 max-xl:justify-center max-xl:border-t max-xl:border-zinc-100 max-xl:px-0 max-xl:pt-1.5 max-xl:pb-0"
            >
              <span className="truncate max-xl:sr-only">{section.title}</span>
              {failing && isMachineSection(section) && (
                <span
                  data-testid="sidebar-failing"
                  title={failing}
                  className="ml-auto shrink-0 text-red-600 max-xl:ml-0"
                >
                  <span className="max-xl:sr-only">{failing}</span>
                  <span aria-hidden className="hidden max-xl:inline">
                    {/^\d+/.exec(failing)?.[0] ?? "!"}
                  </span>
                </span>
              )}
            </h2>
          )}
          <ul className="flex flex-col gap-px">
            {section.entries.map((entry) => (
              <li key={entry.route}>
                <Entry
                  route={entry.route}
                  title={entry.title}
                  here={entry.route === here}
                  agents={agents}
                  recording={recording}
                />
              </li>
            ))}
          </ul>
        </section>
      ))}
    </nav>
  );
}

function Entry({
  route,
  title,
  here,
  agents,
  recording,
}: {
  route: Route;
  title: string;
  here: boolean;
  agents: number;
  recording: RecordingStatus | null;
}) {
  const Icon = ICONS[route];
  const named = route === "recordings" ? (recording?.named ?? null) : null;
  // The tests and the command palette find the areas by these names.
  const marks =
    route === "agents"
      ? {
          "data-testid": "agents",
          "data-connected": agents,
          title: connectedWords(agents),
        }
      : route === "recordings"
        ? {
            "data-testid": "recordings",
            "data-recording": named
              ? "named"
              : recording?.auto
                ? "auto"
                : "none",
          }
        : {};
  return (
    <a
      tabIndex={0}
      href={routeHash(route)}
      aria-current={here ? "page" : undefined}
      aria-label={named ? `${title}: recording ${named.name}` : undefined}
      title={title}
      {...marks}
      className={clsx(
        "relative flex h-8 items-center gap-2.5 rounded-lg px-2 max-xl:justify-center max-xl:px-0",
        here
          ? "bg-zinc-100 font-medium text-zinc-900"
          : "text-zinc-600 hover:bg-zinc-50 hover:text-zinc-900",
        FOCUS,
      )}
    >
      <Icon
        className={clsx(
          "size-4 shrink-0",
          here ? "text-indigo-500" : "text-zinc-400",
        )}
      />
      <span className="truncate max-xl:sr-only">{title}</span>
      {route === "agents" && agents > 0 && (
        <span
          aria-hidden
          className="ml-auto size-1.5 shrink-0 rounded-full bg-indigo-500 max-xl:absolute max-xl:top-1.5 max-xl:right-2"
        />
      )}
      {named && (
        <span className="ml-auto flex shrink-0 items-center gap-1.5 text-indigo-600 max-xl:absolute max-xl:top-1.5 max-xl:right-2">
          <span aria-hidden className="size-1.5 rounded-full bg-indigo-500" />
          <span className="max-xl:hidden">
            <Clock startedNs={named.startedNs} />
          </span>
        </span>
      )}
    </a>
  );
}

/**
 * How long a recording has run, written in place once a second rather than through
 * React, and padded so it never moves the words beside it.
 */
function Clock({ startedNs }: { startedNs: bigint }) {
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const write = () => {
      if (ref.current) {
        ref.current.textContent = elapsedText(startedNs, Date.now());
      }
    };
    write();
    const timer = setInterval(write, 1000);
    return () => clearInterval(timer);
  }, [startedNs]);
  return (
    <span
      ref={ref}
      data-testid="recording-clock"
      className={clsx("text-xs", NUMBER)}
    />
  );
}
