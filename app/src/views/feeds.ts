import { compose } from "../dialogs";
import { h, icon, wordmark } from "../dom";
import { avatar, number } from "../format";
import { still } from "../inline";
import { empty, loader, pagedList, type List } from "../list";
import { postCard } from "../post";
import { go, type View } from "../router";
import { state } from "../state";
import type { FeedItem, Page, Read, User } from "../types";

export const postList = (request: (cursor: number | null) => Read, none: () => HTMLElement, first?: (items: FeedItem[]) => void): List =>
  pagedList<FeedItem>({ request, draw: (item) => postCard(item), empty: none, first });

/** Clips as a wall of pictures. */
export function clipGrid(request: (cursor: number | null) => Read, none: () => HTMLElement): List {
  const list = pagedList<FeedItem>({ request, empty: none, draw: ({ post }) => post?.media
    ? h("a", { class: "tile", href: `#/clip/${post.id}`, "aria-label": `Clip by ${post.author.display_name}${post.body ? `: ${post.body}` : ""}` },
        still(post.media), post.likes ? h("span", null, icon("like"), number(post.likes)) : null) : null });
  list.querySelector(".items")!.classList.add("grid");
  return list;
}

/** Adds the user's own new posts to the top of a list while it's on screen. */
function live(list: List, wants: (item: FeedItem) => boolean): Pick<View, "leave" | "enter"> {
  const add = (e: Event) => { const item = (e as CustomEvent<FeedItem>).detail; if (wants(item)) list.prepend(postCard(item)); };
  const enter = () => document.addEventListener("rivet:posted", add);
  enter();
  return { enter, leave: () => document.removeEventListener("rivet:posted", add) };
}

/** You, then whoever posted lately. A hot ring means there's a clip to watch. */
function tray(items: FeedItem[]): HTMLElement[] {
  const people = new Map<string, { user: User; clip: number | null }>();
  for (const { post } of items) {
    if (!post || post.author.handle === state.me!.handle) continue;
    const known = people.get(post.author.handle);
    if (!known) people.set(post.author.handle, { user: post.author, clip: post.media ? post.id : null });
    else if (known.clip === null && post.media) known.clip = post.id;
  }
  return [
    h("button", { onclick: () => compose(), "aria-label": "Write a post" }, h("div", { class: "ring" }, avatar(state.me!), h("b", null, icon("compose"))), h("span", null, "You")),
    ...[...people.values()].slice(0, 20).map(({ user, clip }) =>
      h("a", { href: clip ? `#/clip/${clip}` : `#/u/${user.handle}`, "aria-label": clip ? `Watch @${user.handle}'s clip` : `@${user.handle}` },
        h("div", { class: clip ? "ring hot" : "ring" }, avatar(user)), h("span", null, user.handle))),
  ];
}

export function home(which: string): View {
  const kind = which === "popular" ? "popular" : "home";
  const row = h("div", { class: "tray", role: "group", "aria-label": "People who posted lately" }, tray([]));
  const list = postList((cursor) => ({ kind, cursor }), () => kind === "home"
    ? empty("It's quiet here", "Follow a few people and their posts will show up on this page.",
        h("a", { class: "button", href: "#/home/popular" }, "See what's popular"))
    : empty("Nothing here yet", "Be the first to post something.", h("button", { class: "button", onclick: () => compose() }, "Write a post")),
    (items) => row.replaceChildren(...tray(items)));
  const node = h("div", { class: "page" },
    h("header", { class: "bar home" }, h("h1", { class: "sr" }, "Home"), wordmark(),
      tabs("Home", [["Following", "#/home", kind === "home"], ["Popular", "#/home/popular", kind === "popular"]]),
      h("button", { class: "round", "aria-label": "Refresh", title: "Refresh", onclick: () => list.reload() }, icon("refresh"))),
    row, h("button", { class: "prompt home", onclick: () => compose() }, avatar(state.me!), "What's on your mind?", h("i", { class: "button", "aria-hidden": "true" }, "Post")), list);
  return { title: "Home", node, ...live(list, (i) => kind === "home" && i.post?.reply_to === null) };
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
    ? clipGrid((cursor) => ({ kind: "clips", cursor }), () => empty("No clips yet", "Share a direct link to a vertical video to start.", h("button", { class: "button", onclick: () => compose({ clip: true }) }, "Add a clip")))
    : postList((cursor) => ({ kind: "recent", cursor }), () => empty("Nothing here yet", "Be the first to post something.", h("button", { class: "button", onclick: () => compose() }, "Write a post")));
  const node = searchPage("Explore", "", tabs("Explore", [["Latest", "#/explore/recent", !wall], ["Clips", "#/explore/clips", wall]]), list);
  return { title: "Explore", node, ...live(list, (i) => !wall && i.post?.reply_to === null) };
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
