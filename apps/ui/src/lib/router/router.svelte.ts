// History API routing: the server answers index.html to any unknown path.
class Router {
  path = $state(typeof location === "undefined" ? "/" : location.pathname);

  constructor() {
    if (typeof window !== "undefined") {
      window.addEventListener("popstate", () => (this.path = location.pathname));
    }
  }

  navigate(to: string, { replace = false } = {}) {
    if (to === location.pathname && !replace) return;
    history[replace ? "replaceState" : "pushState"](null, "", to);
    this.path = new URL(to, location.href).pathname;
    window.scrollTo(0, 0);
  }

  /** `<a href="/bots" onclick={router.follow}>`: navigates without reloading. */
  follow = (e: MouseEvent) => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) {
      return;
    }
    const link = e.currentTarget as HTMLAnchorElement;
    e.preventDefault();
    this.navigate(link.pathname);
  };
}

export const router = new Router();
