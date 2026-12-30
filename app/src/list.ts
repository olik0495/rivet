import { asError, read, saved } from "./api";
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

let pressed = false;
for (const [name, on] of [["pointerdown", true], ["pointerup", false], ["pointercancel", false]] as const)
  document.addEventListener(name, () => { if (on) pressed = true; else setTimeout(() => { pressed = false; document.dispatchEvent(new Event("rivet:released")); }); }, true);
/** Waits until nobody is pressing anything, so a tap can't land on something that just moved there.
 * At most a second, because letting go outside the window goes unnoticed. */
export const released = (): Promise<void> => pressed ? new Promise((done) => {
  document.addEventListener("rivet:released", () => done(), { once: true });
  setTimeout(done, 1000);
}) : Promise.resolve();

/** A loading sign only shows when there's really something to wait for. */
const PATIENCE = 90;

/** Loads one thing and shows its loading, error and saved states. What was
 * there the last time shows first, and is only drawn again if it changed. */
export function loader<T>(request: Read, draw: (data: T, reload: () => void) => Child, rows?: number): HTMLElement {
  const box = h("div", { class: "loader" });
  const load = async () => {
    let shown = "";
    let done = false;
    const wait = setTimeout(() => { if (!shown) box.replaceChildren(skeleton(rows)); }, box.childElementCount ? 0 : PATIENCE);
    const put = (data: T, note: HTMLElement | null) => {
      clearTimeout(wait);
      const text = JSON.stringify(data);
      if (text === shown) { if (note) box.prepend(note); return; }
      box.classList.toggle("again", !!shown);
      shown = text;
      const parts = h("div", null, note, draw(data, load));
      box.replaceChildren(...parts.childNodes);
    };
    saved<T>(request).then((old) => { if (old && !done) put(old, null); }, () => {});
    try {
      const loaded = await read<T>(request);
      await released();
      done = true;
      put(loaded.data, staleNote(loaded, load));
    } catch (e) {
      done = true;
      clearTimeout(wait);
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

export interface List extends HTMLElement { reload(): Promise<void>; prepend(node: Node): void }

const nameOf = (item: unknown): unknown => {
  const { item_id, id, handle } = (Array.isArray(item) ? item[0] : item) as { item_id?: number; id?: number; handle?: string };
  return item_id ?? id ?? handle;
};

/** An endless list. What was there the last time shows first, and the next
 * page loads shortly before the end is reached. */
export function pagedList<T>(options: {
  request: (cursor: number | null) => Read;
  draw: (item: T) => Node | null;
  empty: () => HTMLElement;
  /** Gets the first page, for things shown above the list. `real` is false for a saved copy. */
  first?: (items: T[], real: boolean) => void;
  /** Turns what the server sends into rows. */
  group?: (items: unknown[]) => T[];
  /** Puts a saved item right with what's known since. */
  touch?: (item: T) => void;
}): List {
  const head = h("div");
  const items = h("div", { class: "items" });
  const foot = h("div", { class: "foot" });
  const box = h("div", { class: "list" }, head, items, foot) as unknown as List;
  let cursor: number | null = null;
  let loading = false;
  let settled = false; // the real first page has been here
  let run = 0;
  let drawn = new Map<unknown, { text: string; node: Node }>(); // the first page

  const watch = new IntersectionObserver((entries) => {
    if (entries.some((e) => e.isIntersecting) && cursor !== null && !loading) void load();
  }, { rootMargin: "600px" });
  watch.observe(foot);

  /** Rows that stayed the same keep their place, so nothing blinks. */
  function fill(rows: T[]): void {
    const now: typeof drawn = new Map();
    rows.forEach((item, i) => {
      const name = nameOf(item) ?? i;
      const text = JSON.stringify(item);
      const old = drawn.get(name);
      const node = old?.text === text ? old.node : options.draw(item);
      if (!node) return;
      if (!old) arrive(node, drawn.size ? 0 : i);
      now.set(name, { text, node });
    });
    drawn = now;
    let at = items.firstChild;
    for (const { node } of now.values()) if (node === at) at = at.nextSibling; else items.insertBefore(node, at);
    while (at) { const next: ChildNode | null = at.nextSibling; at.remove(); at = next; }
  }
  const rowsOf = (page: Page<T>) => options.group ? options.group(page.items) : page.items;

  async function load(): Promise<void> {
    const mine = ++run;
    const first = cursor === null;
    const bare = !items.childElementCount;
    let done = false;
    loading = true;
    const wait = !first ? foot.replaceChildren(skeleton(1)) : bare ? setTimeout(() => foot.replaceChildren(skeleton(4)), PATIENCE) : 0;
    if (first && bare) saved<Page<T>>(options.request(null)).then((old) => {
      if (done || mine !== run || !old?.items.length) return;
      clearTimeout(wait as number);
      foot.replaceChildren();
      const rows = rowsOf(old);
      if (options.touch) rows.forEach(options.touch);
      fill(rows);
      options.first?.(rows, false);
    }, () => {});
    try {
      const loaded = await read<Page<T>>(options.request(cursor));
      if (first) await released();
      done = true;
      if (mine !== run) return;
      const rows = rowsOf(loaded.data);
      if (first) {
        const note = staleNote(loaded, () => void box.reload());
        head.replaceChildren(...(note ? [note] : []));
        fill(rows);
        settled = true;
        options.first?.(rows, true);
      } else for (const item of rows) { const node = options.draw(item); if (node) items.append(node); }
      cursor = loaded.stale ? null : loaded.data.next;
      foot.replaceChildren();
      if (!items.childElementCount && cursor === null) foot.append(options.empty());
      // A short page can leave the end in view, which the observer won't report twice.
      if (cursor !== null) { watch.unobserve(foot); watch.observe(foot); }
    } catch (e) {
      done = true;
      if (mine !== run) return;
      if (first && !settled) { drawn.clear(); items.replaceChildren(); }
      foot.replaceChildren(failure(asError(e), () => void load()));
    } finally {
      clearTimeout(wait as number);
      if (mine === run) loading = false;
    }
  }

  box.reload = () => { cursor = null; return load(); };
  box.prepend = (node) => { arrive(node); items.prepend(node); foot.querySelector(".state")?.remove(); };
  void load();
  return box;
}
