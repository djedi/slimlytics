/**
 * Page views for sites without a router event (`./wordpress`, `./shopify`): the first page plus
 * client-side navigation observed through the History API.
 */
import type { NextAnalytics } from './nextjs';

/** How long a Back/Forward entry must stay open before it counts; see `onPopState`. */
const POPSTATE_DELAY = 100;

/** True while the browser prerenders a page the visitor has not opened. */
export const speculative = () => (document as Document & { prerendering?: boolean }).prerendering;

/** `pathOnly` treats a query-only change as a refinement of the current page. Returns a cleanup. */
export function observeNavigation(analytics: NextAnalytics, { pathOnly = false } = {}): () => void {
  const controller = new AbortController();
  const { signal } = controller;
  const query = () => pathOnly ? '' : location.search;

  const record = () => speculative() ? undefined : analytics.route(location.pathname, query());
  const first = () => {
    // Every classic navigation is a new document: do not leave its page view to the batch timer.
    if (record()) void analytics.flush();
  };
  // Speculative loading can run a page the visitor never opens.
  if (speculative()) {
    document.addEventListener('prerenderingchange', first, { once: true, signal });
  } else first();

  // replaceState is deliberately not counted: it refines the current screen (filters, infinite scroll).
  const previous = history.pushState;
  const wrapped: History['pushState'] = function (this: History, ...args) {
    // Compare the actual URL: replaceState may have refined it since the last recorded route.
    const { pathname } = location;
    const search = query();
    previous.apply(this, args);
    if (!signal.aborted && (pathname !== location.pathname || search !== query())) {
      cancel(); // A pending Back/Forward entry no longer owns the current URL.
      record();
    }
  };
  history.pushState = wrapped;

  // A client-side router may reload when it has no copy of the page. The new document then counts
  // itself, so an entry that is about to unload must not be counted here as well.
  let timer: ReturnType<typeof setTimeout> | undefined;
  const cancel = () => clearTimeout(timer);
  const onPopState = () => {
    cancel();
    timer = setTimeout(record, POPSTATE_DELAY);
  };
  addEventListener('popstate', onPopState, { signal });
  // Fragment traversal fires popstate before hashchange. Compare the browser's URLs,
  // not the last recorded route, which may predate a theme's replaceState.
  addEventListener('hashchange', ({ oldURL, newURL }) => {
    if (newURL === location.href && oldURL.split('#')[0] === newURL.split('#')[0]) cancel();
  }, { signal });
  addEventListener('beforeunload', cancel, { signal });

  return () => {
    controller.abort();
    cancel();
    // Never overwrite a router wrapper installed after ours.
    if (history.pushState === wrapped) history.pushState = previous;
  };
}
