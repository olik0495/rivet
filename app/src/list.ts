import { asError, read } from "./api";
import { h, logo, type Child } from "./dom";
import { fullTime } from "./format";
import type { AppError, Loaded, Page, Read } from "./types";

export function empty(title: string, text: string, ...actions: Child[]): HTMLElement {
  return h("div", { class: "state" }, logo(), h("h2", null, title), h("p", null, text), actions);
}

export function failure(error: AppError, retry: () => void): HTMLElement {
  const title = error.code === "offline" ? "You're offline" : error.code === "daily_limit" ? "Full for today" : "That didn't load";
  return h("div", { class: "state", role: "alert" }, h("h2", null, title), h("p", null, error.message),
    h("button", { class: "button", onclick: retry }, "Try again"));
}

export function staleNote(loaded: Loaded<unknown>, retry: () => void): HTMLElement | null {
  if (!loaded.stale) return null;
  return h("div", { class: "note", role: "status" },
    h("span", null, `${loaded.stale.message} Showing what was saved ${loaded.saved_at ? fullTime(loaded.saved_at) : "earlier"}.`),
    h("button", { class: "link", onclick: retry }, "Retry"));
}

export function skeleton(rows = 4): HTMLElement {
  return h("div", { class: "skeleton", "aria-label": "Loading", role: "status" },
    Array.from({ length: rows }, () => h("div", null, h("i"), h("b"), h("b"))));
}

/** Loads one thing and shows its loading, error and saved states. */
export function loader<T>(request: Read, draw: (data: T, reload: () => void) => Child, rows?: number): HTMLElement {
  const box = h("div", { class: "loader" });
  const load = async () => {
    box.replaceChildren(skeleton(rows));
    try {
      const loaded = await read<T>(request);
      const parts = h("div", null, staleNote(loaded, load), draw(loaded.data, load));
      box.replaceChildren(...parts.childNodes);
    } catch (e) {
      box.replaceChildren(failure(asError(e), load));
    }
  };
  void load();
  return box;
}

/** Lets a new row come in, a moment after the one before it. */
export function arrive(node: Node, place = 0): void {
  if (!(node instanceof HTMLElement)) return;
  node.style.setProperty("--place", String(Math.min(place, 9)));
  node.classList.add("fresh");
  node.addEventListener("animationend", (e) => { if (e.target === node) node.classList.remove("fresh"); });
}

export interface List extends HTMLElement { reload(): void; prepend(node: Node): void }

/** An endless list. The next page loads shortly before the end is reached. */
export function pagedList<T>(options: {
  request: (cursor: number | null) => Read;
  draw: (item: T) => Node | null;
  empty: () => HTMLElement;
  /** Gets the first page, for things shown above the list. */
  first?: (items: T[]) => void;
}): List {
  const items = h("div", { class: "items" });
  const foot = h("div", { class: "foot" });
  const box = h("div", { class: "list" }, items, foot) as unknown as List;
  let cursor: number | null = null;
  let loading = false;
  let run = 0;

  const watch = new IntersectionObserver((entries) => {
    if (entries.some((e) => e.isIntersecting) && cursor !== null && !loading) void load();
  }, { rootMargin: "600px" });
  watch.observe(foot);

  async function load(): Promise<void> {
    const mine = ++run;
    const first = cursor === null;
    loading = true;
    foot.replaceChildren(skeleton(first ? 4 : 1));
    try {
      const loaded = await read<Page<T>>(options.request(cursor));
      if (mine !== run) return;
      if (first) { items.replaceChildren(); options.first?.(loaded.data.items); }
      const note = staleNote(loaded, () => box.reload());
      if (note) items.append(note);
      loaded.data.items.forEach((item, i) => {
        const node = options.draw(item);
        if (!node) return;
        if (first) arrive(node, i);
        items.append(node);
      });
      cursor = loaded.stale ? null : loaded.data.next;
      foot.replaceChildren();
      if (!items.querySelector(":scope > :not(.note)") && cursor === null) foot.append(options.empty());
      // A short page can leave the end in view, which the observer won't report twice.
      if (cursor !== null) { watch.unobserve(foot); watch.observe(foot); }
    } catch (e) {
      if (mine !== run) return;
      foot.replaceChildren(failure(asError(e), () => void load()));
    } finally {
      if (mine === run) loading = false;
    }
  }

  box.reload = () => { cursor = null; items.replaceChildren(); void load(); };
  box.prepend = (node) => { arrive(node); items.prepend(node); foot.querySelector(".state")?.remove(); };
  void load();
  return box;
}
