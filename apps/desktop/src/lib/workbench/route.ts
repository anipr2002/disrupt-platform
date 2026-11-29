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

/** The app's areas, which are about no one machine. */
export const APP_AREAS = ["machines", "floor", "agents", "recordings"] as const;
export type AppArea = (typeof APP_AREAS)[number];

/** The pages of the open live source, a ROS bridge: its panels, live. */
export const SOURCE_PAGES = ["live"] as const;
export type SourcePage = (typeof SOURCE_PAGES)[number];

export type Route = MachinePage | AppArea | SourcePage;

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
  floor: "Factory floor",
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
