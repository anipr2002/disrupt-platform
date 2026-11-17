import { useCallback, useSyncExternalStore } from "react";
import { HOME, parseRoute, type Route, routeHash } from "./route";

const subscribe = (changed: () => void) => {
  window.addEventListener("hashchange", changed);
  return () => window.removeEventListener("hashchange", changed);
};

const current = () => parseRoute(window.location.hash);

// The page is exported ahead of time with no address to read, so it is drawn at home
// first and moves to the place in the address as it starts.
const beforeStart = () => HOME;

/**
 * Where in the app the person is, read from the address's fragment, and a way to go
 * somewhere else. Going is a change of fragment, so the browser's back and forward
 * work and nothing is loaded again.
 */
export function useRoute(): [Route, (to: Route) => void] {
  const route = useSyncExternalStore(subscribe, current, beforeStart);
  const go = useCallback((to: Route) => {
    if (parseRoute(window.location.hash) !== to) {
      window.location.hash = routeHash(to);
    }
  }, []);
  return [route, go];
}
