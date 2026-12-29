import "@fontsource-variable/onest";
import "./styles.css";
import { asError, checkUpdate, info, resume } from "./api";
import { closeTop, compose } from "./dialogs";
import { h, icon, logo, wordmark, type Icon } from "./dom";
import { avatar } from "./format";
import { empty, failure } from "./list";
import { go, page, path, startRouter, type View } from "./router";
import { APP, state } from "./state";
import type { Me } from "./types";
import { endLive, goLive, markOnline, unread } from "./live";
import { chat, chats } from "./views/chats";
import { clips } from "./views/clips";
import { explore, home, search } from "./views/feeds";
import { rail } from "./rail";
import { moderation } from "./views/moderation";
import { blocked, people, profile } from "./views/profile";
import { settings, updateBanner } from "./views/settings";
import { thread } from "./views/thread";
import { welcome } from "./views/welcome";

const app = document.getElementById("app")!;

// Android's back button asks this first. See MainActivity.kt.
(window as { rivetBack?: () => boolean }).rivetBack = closeTop;

function route(parts: string[], query: URLSearchParams): View {
  const [first, second = "", third] = parts;
  switch (first) {
    case "home": return home(second);
    case "explore": return explore(second);
    case "search": return search(query.get("q") ?? "");
    case "clips": return clips();
    case "clip": return clips(Number(second) || undefined);
    case "p": return thread(Number(second) || 0);
    case "u": return third === "followers" || third === "following" ? people(second, third) : profile(second, third);
    case "chats": return chats();
    case "chat": return chat(second.toLowerCase());
    case "settings": return settings(leave);
    case "blocked": return blocked();
    case "moderation": return moderation();
    default: return { title: "Not found", node: page("Not found", empty("Nothing here", "This page doesn't exist.")) };
  }
}

function enter(me: Me): void {
  state.me = me;
  const nav: [string, string, Icon | "profile"][] = [["Home", "/home", "home"], ["Explore", "/explore/recent", "explore"], ["Clips", "/clips", "clips"],
    ["Chats", "/chats", "chats"], ["Profile", `/u/${me.handle}`, "profile"], ["Settings", "/settings", "settings"]];
  const links = nav.map(([label, to, name]) => h("a", { href: `#${to}`, title: label, "aria-label": label }, name === "profile" ? avatar(me) : icon(name), h("span", null, label)));
  links[4]!.dataset.me = "";
  const badge = h("b", { class: "badge", hidden: true });
  links[3]!.append(badge);
  count = () => {
    const n = unread();
    if (String(n) !== badge.textContent) badge.replaceWith(badge); // starts its animation again
    badge.hidden = !n;
    badge.textContent = n > 99 ? "99+" : String(n);
    links[3]!.setAttribute("aria-label", n ? `Chats, ${n} unread` : "Chats");
  };
  const slot = h("main", { class: "slot" });
  const side = rail();
  const scroller = h("div", { id: "view" }, slot, side.node);
  app.replaceChildren(h("div", { class: "shell" },
    h("nav", { class: "side", "aria-label": "Main" }, h("a", { class: "brand", href: "#/home", "aria-label": `${APP} home` }, logo(), h("span", null, wordmark())), links,
      h("button", { class: "button new", title: "New post", "aria-label": "New post", onclick: () => compose() }, icon("compose"), h("span", null, "Post")),
      h("a", { class: "account", href: `#/u/${me.handle}`, tabindex: -1, "aria-hidden": "true" }, avatar(me), h("span", null, h("b", null, me.display_name), `@${me.handle}`))),
    scroller));
  if (me.suspended) app.prepend(h("div", { class: "note", role: "alert" }, "Your account is suspended. You can read, but not post or interact."));
  startRouter(scroller, slot, route, (now) => {
    markOnline(slot);
    side.refresh();
    const root = now.split(/[/?]/)[1];
    links.forEach((a, i) => {
      const to = nav[i]![1];
      const on = to.startsWith("/u/") ? now === to || now.startsWith(`${to}/`) : to.split("/")[1] === (root === "clip" ? "clips" : root === "chat" ? "chats" : root);
      if (on) a.setAttribute("aria-current", "page"); else a.removeAttribute("aria-current");
    });
    document.body.dataset.view = root;
  });
  goLive();
}

let count = () => {};
document.addEventListener("rivet:inbox", () => count());

function leave(notice?: string): void {
  state.me = null;
  endLive();
  delete document.body.dataset.view;
  history.replaceState({ key: 0 }, "", "#/home");
  app.replaceChildren(welcome(enter, notice));
}

addEventListener("keydown", (e) => {
  if (e.ctrlKey || e.metaKey || e.altKey || !state.me) return;
  const typing = (e.target as HTMLElement).closest?.("input, textarea, select, dialog, .menu");
  if (e.key === "n" && !typing) { e.preventDefault(); compose(); }
  if (e.key === "/" && !typing) { e.preventDefault(); if (!path().startsWith("/explore")) go("/explore/recent"); setTimeout(() => document.querySelector<HTMLElement>(".search input")?.focus()); }
});

// A middle click would open a second, empty window.
addEventListener("auxclick", (e) => { if ((e.target as Element).closest?.("a")) e.preventDefault(); });

async function start(): Promise<void> {
  app.replaceChildren(h("div", { class: "splash", role: "status", "aria-label": "Starting" }, logo()));
  try {
    state.info = await info();
    const loaded = await resume();
    if (!loaded) return leave();
    if (path() === "/") history.replaceState({ key: 0 }, "", "#/home");
    enter(loaded.data);
  } catch (e) {
    app.replaceChildren(h("main", { class: "splash" }, failure(asError(e), () => void start())));
    return;
  }
  checkUpdate(false).then((u) => u && app.prepend(updateBanner(u)), () => {});
}
void start();
