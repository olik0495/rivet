import { compose } from "../dialogs";
import { h, icon, wordmark } from "../dom";
import { avatar, number } from "../format";
import { still } from "../inline";
import { empty, loader, pagedList, type List } from "../list";
import { postCard, touched } from "../post";
import { go, type View } from "../router";
import { drawTray, refreshStories } from "../stories";
import { news } from "./activity";
import { state } from "../state";
import type { FeedItem, Page, Read, User } from "../types";

export const postList = (request: (cursor: number | null) => Read, none: () => HTMLElement, first?: (items: FeedItem[], real: boolean) => void): List =>
  pagedList<FeedItem>({ request, draw: (item) => postCard(item), empty: none, first, touch: touched });

/** Clips as a wall of pictures. */
export function clipGrid(request: (cursor: number | null) => Read, none: () => HTMLElement): List {
  const list = pagedList<FeedItem>({ request, empty: none, draw: ({ post }) => post?.media
    ? h("a", { class: "tile", href: `#/clip/${post.id}`, "aria-label": `Clip by ${post.author.display_name}${post.body ? `: ${post.body}` : ""}` },
        still(post.media), post.likes ? h("span", null, icon("like"), number(post.likes)) : null) : null });
  list.querySelector(".items")!.classList.add("grid");
  return list;
}

/** Clips and posts are two separate things. */
const isPost = ({ post }: FeedItem) => post?.reply_to === null && !post.media?.in_clips;

/** Adds the user's own new posts to the top of a list while it's on screen. */
function live(list: List, wants: (item: FeedItem) => boolean): Pick<View, "leave" | "enter" | "refresh"> {
  const add = (e: Event) => { const item = (e as CustomEvent<FeedItem>).detail; if (wants(item)) list.prepend(postCard(item)); };
  const enter = () => document.addEventListener("rivet:posted", add);
  enter();
  return { enter, leave: () => document.removeEventListener("rivet:posted", add), refresh: () => list.reload() };
}

export function home(which: string): View {
  const kind = which === "popular" ? "popular" : "home";
  const row = h("div", { class: "tray", role: "group", "aria-label": "Stories" });
  let lately: User[] = [];
  const faces = () => drawTray(row, lately);
  faces();
  const list = postList((cursor) => ({ kind, cursor }), () => kind === "home"
    ? empty("It's quiet here", "Follow a few people and their posts will show up on this page.",
        h("a", { class: "button", href: "#/home/popular" }, "See what's popular"))
    : empty("Nothing here yet", "Be the first to post something.", h("button", { class: "button", onclick: () => compose() }, "Write a post")),
    (items) => { lately = [...new Map(items.flatMap((i) => (i.post ? [[i.post.author.handle, i.post.author] as const] : []))).values()]; faces(); });
  const bell = h("a", { class: "round bell", href: "#/activity" }, icon("bell"), h("b", { class: "badge" }));
  const ring = () => { bell.lastElementChild!.textContent = news > 99 ? "99+" : String(news); (bell.lastElementChild as HTMLElement).hidden = !news; bell.setAttribute("aria-label", news ? `Activity, ${news} new` : "Activity"); };
  ring();
  const again = h("button", { class: "round again", "aria-label": "Refresh", title: "Refresh", onclick: () => { again.classList.add("turning"); void refresh().finally(() => again.classList.remove("turning")); } }, icon("refresh"));
  const refresh = () => Promise.all([list.reload(), refreshStories()]);
  const node = h("div", { class: "page" },
    h("header", { class: "bar home" }, h("h1", { class: "sr" }, "Home"), wordmark(),
      tabs("Home", [["Following", "#/home", kind === "home"], ["Popular", "#/home/popular", kind === "popular"]]),
      again, bell),
    row, h("button", { class: "prompt home", onclick: () => compose() }, avatar(state.me!), "What's on your mind?", h("span", { class: "kinds", "aria-hidden": "true" }, icon("photo"), icon("clips"))), list);
  const feed = live(list, (i) => kind === "home" && isPost(i));
  const enter = () => { document.addEventListener("rivet:stories", faces); document.addEventListener("rivet:news", ring); faces(); ring(); };
  enter();
  void refreshStories();
  return { title: "Home", node, refresh, enter: () => { feed.enter!(); enter(); }, leave: () => { feed.leave!(); document.removeEventListener("rivet:stories", faces); document.removeEventListener("rivet:news", ring); } };
}

export function searchBox(value = ""): HTMLElement {
  const input = h("input", { type: "search", value, placeholder: "Search posts and people", "aria-label": "Search posts and people", maxlength: 100, enterkeyhint: "search" });
  return h("form", { class: "search", role: "search", onsubmit: (e: Event) => {
    e.preventDefault();
    if (input.value.trim()) go(`/search?q=${encodeURIComponent(input.value.trim())}`);
  } }, icon("explore"), input);
}

export const tabs = (label: string, items: [string, string, boolean][]) =>
  h("nav", { class: "tabs", "aria-label": label }, items.map(([text, href, on]) => h("a", { href, "aria-current": on ? "page" : null }, text)));

const searchPage = (title: string, value: string, ...children: Node[]) =>
  h("div", { class: "page" }, h("header", { class: "bar" }, h("h1", { class: "sr" }, title), searchBox(value)), children);

export function explore(which: string): View {
  const wall = which === "clips";
  const list = wall
    ? clipGrid((cursor) => ({ kind: "clips", cursor }), () => empty("No clips yet", "Share the first video.", h("button", { class: "button", onclick: () => compose({ clip: true }) }, "Add a clip")))
    : postList((cursor) => ({ kind: "recent", cursor }), () => empty("Nothing here yet", "Be the first to post something.", h("button", { class: "button", onclick: () => compose() }, "Write a post")));
  const node = searchPage("Explore", "", tabs("Explore", [["Latest", "#/explore/recent", !wall], ["Clips", "#/explore/clips", wall]]), list);
  return { title: "Explore", node, ...live(list, (i) => !wall && isPost(i)) };
}

export const userRow = (user: User, extra?: HTMLElement) =>
  h("div", { class: "user", "data-author": user.handle }, avatar(user),
    h("div", null, h("a", { class: "name stretched", href: `#/u/${user.handle}` }, user.display_name), h("span", { class: "handle" }, `@${user.handle}`)), extra);

export function search(q: string): View {
  const people = loader<Page<User>>({ kind: "search_users", q }, (found) =>
    found.items.length ? found.items.slice(0, 8).map((u) => userRow(u)) : h("p", { class: "hint pad" }, "No handles start with that."), 1);
  const posts = postList((cursor) => ({ kind: "search_posts", q, cursor }), () => empty("No posts found", "Try fewer or different words."));
  return { title: `Search: ${q}`, node: searchPage("Search", q, h("h2", { class: "section" }, "People"), people, h("h2", { class: "section" }, "Posts"), posts) };
}
