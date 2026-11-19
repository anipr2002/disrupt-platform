/**
 * Keeps the address's fragment, which holds the place shown (`route.ts`), when Next's
 * router writes the address.
 *
 * Next's router reads the address as it begins to start the app, and writes the
 * address it last went to into the browser's history: once React has drawn the page,
 * and again whenever its own state changes, as it does in development. It never hears
 * of a change of fragment, which the app makes itself. So a place gone to after Next
 * read the address, by a click in the sidebar or a link followed while the page was
 * still starting, was written over with no `hashchange` to say so, and the app opened
 * at home. On a busy computer that window lasts seconds.
 *
 * Within the page the fragment is the app's, so a write of Next's own to the same page
 * keeps the fragment the address has now. `src/instrumentation-client.ts` puts this in
 * place before Next starts. Only Next's replacing writes are changed: it adds an entry
 * to the history only when it is asked to navigate, which this app never does.
 */

/** Whether `data` is the state Next's router writes with an address. */
function isNexts(data: unknown): boolean {
  return (
    typeof data === "object" &&
    data !== null &&
    (data as { __NA?: unknown }).__NA === true
  );
}

/**
 * The address to write in place of `url` while the window is at `current`: `url`,
 * with the current fragment when it is Next's write to the same page.
 */
export function keepingFragment(
  current: string,
  url: string,
  data: unknown,
): string {
  const now = new URL(current);
  const next = new URL(url, now);
  if (
    !isNexts(data) ||
    next.origin !== now.origin ||
    next.pathname !== now.pathname ||
    next.search !== now.search
  ) {
    return url;
  }
  next.hash = now.hash;
  return next.href;
}

/** The parts of the window this needs, so it can be tested without a browser. */
export interface HistoryWindow {
  location: { href: string };
  history: {
    replaceState(
      data: unknown,
      unused: string,
      url?: string | URL | null,
    ): void;
  };
}

/** Makes Next's writes to `win`'s history keep the fragment. */
export function keepFragment(win: HistoryWindow): void {
  const replace = win.history.replaceState.bind(win.history);
  win.history.replaceState = (data, unused, url) =>
    replace(
      data,
      unused,
      url == null ? url : keepingFragment(win.location.href, String(url), data),
    );
}
