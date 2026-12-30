import "@fontsource-variable/onest";
import "./styles.css";
import { asError, checkUpdate, info, resume } from "./api";
import { askRename, closeTop, compose, restartAs } from "./dialogs";
import { h, icon, logo, toast, wordmark, type Icon } from "./dom";
import { avatar } from "./format";
import { startNotifications } from "./notifications";
import { empty, failure } from "./list";
import { updateMe } from "./face";
import { go, page, path, refresh, startRouter, type View } from "./router";
import { APP, state } from "./state";
import type { Me, Update } from "./types";
import { endLive, goLive, markOnline, unread } from "./live";
import { chat, chats } from "./views/chats";
import { clips } from "./views/clips";
import { explore, home, search } from "./views/feeds";
import { rail } from "./rail";
import { moderation } from "./views/moderation";
import { blocked, people, profile } from "./views/profile";
import { activity, forgetNews, news, refreshNews } from "./views/activity";
import { forgetStories, refreshStories } from "./stories";
import { listenToFingers } from "./gestures";
import { settings, updateBanner } from "./views/settings";
import { thread } from "./views/thread";
import { welcome } from "./views/welcome";

const app = document.getElementById("app")!;

// Android's back button asks this first. See MainActivity.kt.
(window as { rivetBack?: () => boolean }).rivetBack = closeTop;

// A picture from the phone's keyboard, such as a sticker. Whatever has the
// cursor gets it as if it was pasted. See Pictures.kt.
(window as { rivetPicture?: (type: string, data: string) => void }).rivetPicture = (type, data) => {
  const held = new DataTransfer();
  held.items.add(new File([Uint8Array.from(atob(data), (c) => c.charCodeAt(0))], "picture", { type }));
  const unused = (document.activeElement ?? document.body).dispatchEvent(new ClipboardEvent("paste", { clipboardData: held, bubbles: true, cancelable: true }));
  if (unused) toast("You can send stickers in a chat.");
};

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
    case "activity": return activity();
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
    ["Chats", "/chats", "chats"], ["Activity", "/activity", "bell"], ["Profile", `/u/${me.handle}`, "profile"], ["Settings", "/settings", "settings"]];
  const links = nav.map(([label, to, name]) => h("a", { href: `#${to}`, title: label, "aria-label": label }, name === "profile" ? avatar(me) : icon(name), h("span", null, label)));
  links[5]!.dataset.me = "";
  const badge = h("b", { class: "badge", hidden: true });
  links[3]!.append(badge);
  const ring = h("b", { class: "badge", hidden: true });
  links[4]!.append(ring);
  countNews = () => { ring.hidden = !news; ring.textContent = news > 99 ? "99+" : String(news); links[4]!.setAttribute("aria-label", news ? `Activity, ${news} new` : "Activity"); };
  countNews();
  count = () => {
    const n = unread();
    if (String(n) !== badge.textContent) badge.replaceWith(badge); // starts its animation again
    badge.hidden = !n;
    badge.textContent = n > 99 ? "99+" : String(n);
    links[3]!.setAttribute("aria-label", n ? `Chats, ${n} unread` : "Chats");
  };
  const name = h("b", null, me.display_name);
  renamed = () => { name.textContent = state.me?.display_name ?? ""; };
  const slot = h("main", { class: "slot" });
  const side = rail();
  const scroller = h("div", { id: "view" }, slot, side.node);
  app.replaceChildren(h("div", { class: "shell" },
    h("nav", { class: "side", "aria-label": "Main" }, h("a", { class: "brand", href: "#/home", "aria-label": `${APP} home` }, logo(), h("span", null, wordmark())), links,
      h("button", { class: "button new", title: "New post", "aria-label": "New post", onclick: () => compose() }, icon("compose"), h("span", null, "Post")),
      h("a", { class: "account", href: `#/u/${me.handle}`, tabindex: -1, "aria-hidden": "true" }, avatar(me), h("span", null, name, `@${me.handle}`))),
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
  listenToFingers(scroller);
  goLive();
  void refreshNews();
  offerUpdate();
  startNotifications();
  const notice = sessionStorage.getItem("notice");
  if (notice) { sessionStorage.removeItem("notice"); toast(notice); }
  askRename();
}

// A moderator suggested a username, or it changed on another device.
document.addEventListener("rivet:account", () => void resume().then((now) => {
  if (!now || now.stale || !state.me) return;
  if (now.data.handle !== state.me.handle) return restartAs(now.data.handle);
  updateMe({ rename_to: null, ...now.data });
  askRename();
}, () => {}));

let countNews = () => {};
document.addEventListener("rivet:news", () => countNews());
document.addEventListener("rivet:activity", () => void refreshNews());
// The connection was gone, so something may have been missed.
document.addEventListener("rivet:hello", () => { void refreshNews(); void refreshStories(); });
let count = () => {};
document.addEventListener("rivet:inbox", () => count());
let renamed = () => {};
document.addEventListener("rivet:me", () => renamed());

/** Shown above every screen, also when nobody is logged in yet. */
let update: Update | null = null;
function offerUpdate(): void {
  app.querySelector(":scope > .update")?.remove();
  if (update) app.prepend(updateBanner(update));
}

function leave(notice?: string): void {
  state.me = null;
  endLive();
  forgetNews();
  forgetStories();
  delete document.body.dataset.view;
  history.replaceState({ key: 0 }, "", "#/home");
  app.replaceChildren(welcome(enter, notice));
  offerUpdate();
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
    checkUpdate(false).then((found) => { update = found; if (!document.querySelector(".splash[role=status]")) offerUpdate(); }, () => {});
    const loaded = await resume();
    if (!loaded) return leave();
    if (path() === "/") history.replaceState({ key: 0 }, "", "#/home");
    enter(loaded.data);
    // Started without a connection: get the real account as soon as there is one.
    if (loaded.stale) document.addEventListener("rivet:hello", () => void resume().then((now) => {
      if (!now || now.stale || now.data.handle !== state.me?.handle) return;
      updateMe(now.data);
      if (path() === "/settings") refresh();
    }, () => {}), { once: true });
  } catch (e) {
    app.replaceChildren(h("main", { class: "splash" }, failure(asError(e), () => void start())));
    offerUpdate();
    return;
  }
}
void start();
