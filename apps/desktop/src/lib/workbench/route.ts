/**
 * Where in the app the person is: the home screen, a page of the open machine, or one
 * of the app's areas. Kept in the address's fragment (`#/timeline`), so a reload
 * comes back to the same place and the engine's `?port=` query is left alone.
 */

/** The pages of the open machine, in the order the sidebar lists them. */
export const MACHINE_PAGES = [
  "timeline",
  "dashboards",
  "control",
  "tuning",
  "scene",
  "logs",
  "configure",
  "connect",
] as const;
export type MachinePage = (typeof MACHINE_PAGES)[number];

/**
 * The machine's pages only a Viam machine has. Hidden by the owner's decision
 * (2026-12-08) while the app is shown as Foxglove's equal: listed in no sidebar,
 * palette or shortcuts sheet, and linked to from no other page. Their code and routes
 * stay. A Viam machine is still a source, with its timeline, dashboards, recordings
 * and Stop.
 */
export const VIAM_PAGES = [
  "control",
  "tuning",
  "scene",
  "logs",
  "configure",
  "connect",
] as const satisfies readonly MachinePage[];

/** The switch for `VIAM_PAGES`: true shows them everywhere. */
const VIAM_PAGES_SHOWN = false;

/**
 * Whether the pages only a Viam machine has are shown: `VIAM_PAGES_SHOWN`, or an
 * address that asks for them with `?viam=1`, as the end-to-end tests of those pages
 * do. The query outlives moving between pages, which only changes the fragment.
 */
export function viamPagesShown(search?: string): boolean {
  if (VIAM_PAGES_SHOWN) return true;
  const query =
    search ?? (typeof window === "undefined" ? "" : window.location.search);
  return new URLSearchParams(query).get("viam") === "1";
}

export function isViamPage(page: MachinePage): boolean {
  return (VIAM_PAGES as readonly string[]).includes(page);
}

/** The app's areas, which are about no one machine. */
export const APP_AREAS = ["machines", "agents", "recordings"] as const;
export type AppArea = (typeof APP_AREAS)[number];

/** The pages of the open live source, a ROS bridge: its panels, live. */
export const SOURCE_PAGES = ["live"] as const;
export type SourcePage = (typeof SOURCE_PAGES)[number];

export type Route = MachinePage | AppArea | SourcePage;

/**
 * The places that are a page of words (`Page`), which open under the brand's indigo
 * wash; the rest are the data's, drawn to their edges with nothing behind them.
 */
const WASHED: ReadonlySet<Route> = new Set<Route>([
  "machines",
  "agents",
  "recordings",
  "connect",
]);

/** Whether `route` opens under the brand's wash. */
export const washed = (route: Route): boolean => WASHED.has(route);

/** Where the app opens: the list of machines. */
export const HOME: Route = "machines";

/** What each place is called, in the sidebar and in its title. */
export const ROUTE_TITLES: Record<Route, string> = {
  machines: "Machines",
  timeline: "Timeline",
  dashboards: "Dashboards",
  control: "Control",
  tuning: "Tuning",
  scene: "Scene",
  logs: "Logs",
  configure: "Configure",
  connect: "Connect",
  agents: "Agents",
  recordings: "Recordings",
  live: "Live",
};

const KNOWN = new Set<string>([
  ...MACHINE_PAGES,
  ...APP_AREAS,
  ...SOURCE_PAGES,
]);

export function isMachinePage(route: Route): route is MachinePage {
  return (MACHINE_PAGES as readonly string[]).includes(route);
}

/** Reads a fragment such as `#/control`. Anything else is the home screen. */
export function parseRoute(hash: string): Route {
  const name = hash.replace(/^#\/?/, "").replace(/\/+$/, "");
  return KNOWN.has(name) ? (name as Route) : HOME;
}

/** The fragment for `route`; the home screen's is `#/`. */
export function routeHash(route: Route): string {
  return route === HOME ? "#/" : `#/${route}`;
}
