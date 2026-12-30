import { h } from "./dom";
import { calm, state } from "./state";

export interface View { title: string; node: HTMLElement; /** Called when the view leaves the screen. */ leave?: () => void; /** Called when it comes back. */ enter?: () => void; /** Looks for something new without starting over. */ refresh?: () => unknown }
type Render = (parts: string[], query: URLSearchParams) => View;

interface Kept { view: View; top: number }
const kept = new Map<number, Kept>();
let current: { key: number; path: string; view: View } | null = null;
let main: HTMLElement; // what scrolls
let slot: HTMLElement; // where the screen goes
let render: Render;
let changed: (path: string) => void;
/** Steps in the history from before the last login belong to someone else. */
let run = 0;

export const path = () => location.hash.slice(1) || "/home";

export function startRouter(scroller: HTMLElement, place: HTMLElement, draw: Render, onchange: (path: string) => void): void {
  main = scroller; slot = place; render = draw; changed = onchange; current = null; kept.clear();
  run = Date.now();
  history.replaceState({ key: 0, run }, "");
  show(0, false, "swap");
}

export function go(to: string, replace = false): void {
  if (to === path() && !replace) { main.scrollTo({ top: 0, behavior: calm.matches ? "instant" : "smooth" }); void refreshView(); return; }
  const before = path();
  const key = replace ? (current?.key ?? 0) : (current?.key ?? 0) + 1;
  history[replace ? "replaceState" : "pushState"]({ key, run }, "", `#${to}`);
  show(key, false, replace || (ROOTS.has(root(to)) && ROOTS.has(root(before))) ? "swap" : "forward");
}

export function refresh(): void {
  if (current) { kept.delete(current.key); show(current.key, false, "still"); }
}

export async function refreshView(): Promise<void> {
  if (current?.view.refresh) await current.view.refresh(); else refresh();
}

/** To the tab next to this one, after a swipe. */
export function swipeTo(to: string, way: "next" | "prev"): void {
  const key = (current?.key ?? 0) + 1;
  history.pushState({ key, run }, "", `#${to}`);
  show(key, false, way);
}

/** Screens that were kept in memory are drawn again when you go back to them. */
export const forgetScreens = () => kept.clear();
/** Whether something belongs to a screen you can still go back to. */
export const isKept = (el: Node) => [...kept.values()].some((k) => k.view.node.contains(el));

export const back = () => (current && current.key > 0 ? history.back() : go("/home", true));

/** The screens in the menu. Going between them is a fade, going into something slides. */
const ROOTS = new Set(["home", "explore", "clips", "chats", "settings"]);
const root = (to: string) => to.split(/[/?]/)[1] ?? "home";
type Move = "swap" | "forward" | "back" | "still" | "next" | "prev";

function show(key: number, restore: boolean, move: Move): void {
  if (current) {
    kept.set(current.key, { view: current.view, top: main.scrollTop });
    current.view.leave?.();
  }
  for (const old of kept.keys()) if (old > key || old < key - 8) kept.delete(old);
  const saved = restore ? kept.get(key) : undefined;
  const [route = "", query = ""] = path().split("?");
  const view = saved?.view ?? render(route.split("/").filter(Boolean).map(decodeURIComponent), new URLSearchParams(query));
  current = { key, path: path(), view };
  slot.dataset.move = move;
  slot.replaceChildren(view.node);
  document.title = `${view.title} · Rivet`;
  main.scrollTop = saved?.top ?? 0;
  if (saved) view.enter?.();
  changed(path());
  // Tell screen readers where they are, without stealing focus from a field.
  const heading = slot.querySelector<HTMLElement>("h1");
  if (heading && !main.contains(document.activeElement)) { heading.tabIndex = -1; heading.focus({ preventScroll: true }); }
}

addEventListener("popstate", (e) => {
  if (!main || !state.me) return;
  if (e.state?.run !== run) { kept.clear(); history.replaceState({ key: 0, run }, "", "#/home"); show(0, false, "swap"); return; }
  const key = e.state.key;
  show(key, true, key < (current?.key ?? 0) ? "back" : "forward");
});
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
