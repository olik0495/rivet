import { h } from "./dom";

export interface View { title: string; node: HTMLElement; /** Called when the view leaves the screen. */ leave?: () => void; /** Called when it comes back. */ enter?: () => void }
type Render = (parts: string[], query: URLSearchParams) => View;

interface Kept { view: View; top: number }
const kept = new Map<number, Kept>();
let current: { key: number; path: string; view: View } | null = null;
let main: HTMLElement; // what scrolls
let slot: HTMLElement; // where the screen goes
let render: Render;
let changed: (path: string) => void;

export const path = () => location.hash.slice(1) || "/home";

export function startRouter(scroller: HTMLElement, place: HTMLElement, draw: Render, onchange: (path: string) => void): void {
  main = scroller; slot = place; render = draw; changed = onchange; current = null; kept.clear();
  show(history.state?.key ?? 0, false);
}

export function go(to: string, replace = false): void {
  if (to === path() && !replace) { main.scrollTo({ top: 0 }); refresh(); return; }
  const key = replace ? (current?.key ?? 0) : (current?.key ?? 0) + 1;
  history[replace ? "replaceState" : "pushState"]({ key }, "", `#${to}`);
  show(key, false);
}

export function refresh(): void {
  if (current) { kept.delete(current.key); show(current.key, false); }
}

export const back = () => (current && current.key > 0 ? history.back() : go("/home", true));

function show(key: number, restore: boolean): void {
  if (current) {
    kept.set(current.key, { view: current.view, top: main.scrollTop });
    current.view.leave?.();
  }
  for (const old of kept.keys()) if (old > key || old < key - 8) kept.delete(old);
  const saved = restore ? kept.get(key) : undefined;
  const [route = "", query = ""] = path().split("?");
  const view = saved?.view ?? render(route.split("/").filter(Boolean).map(decodeURIComponent), new URLSearchParams(query));
  current = { key, path: path(), view };
  slot.replaceChildren(view.node);
  document.title = `${view.title} · Rivet`;
  main.scrollTop = saved?.top ?? 0;
  if (saved) view.enter?.();
  changed(path());
  // Tell screen readers where they are, without stealing focus from a field.
  const heading = slot.querySelector<HTMLElement>("h1");
  if (heading && !main.contains(document.activeElement)) { heading.tabIndex = -1; heading.focus({ preventScroll: true }); }
}

addEventListener("popstate", (e) => { if (main) show(e.state?.key ?? 0, true); });
document.addEventListener("click", (e) => {
  const link = (e.target as Element).closest?.("a[href^='#/']");
  if (!link || e.defaultPrevented) return;
  e.preventDefault();
  document.querySelectorAll("dialog[open]").forEach((d) => (d as HTMLDialogElement).close());
  go(link.getAttribute("href")!.slice(1));
});

export function page(title: string, ...children: (Node | null)[]): HTMLElement {
  return h("div", { class: "page" }, h("header", { class: "bar" }, h("h1", null, title)), children);
}
