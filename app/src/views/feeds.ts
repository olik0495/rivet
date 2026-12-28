import { compose } from "../dialogs";
import { h, icon } from "../dom";
import { avatar } from "../format";
import { empty, loader, pagedList, type List } from "../list";
import { postCard } from "../post";
import { go, page, type View } from "../router";
import type { FeedItem, Page, Read, User } from "../types";

export const postList = (request: (cursor: number | null) => Read, none: () => HTMLElement): List =>
  pagedList<FeedItem>({ request, draw: (item) => postCard(item), empty: none });

/** Adds the user's own new posts to the top of a list while it's on screen. */
function live(list: List, wants: (item: FeedItem) => boolean): Pick<View, "leave" | "enter"> {
  const add = (e: Event) => { const item = (e as CustomEvent<FeedItem>).detail; if (wants(item)) list.prepend(postCard(item)); };
  const enter = () => document.addEventListener("rivet:posted", add);
  enter();
  return { enter, leave: () => document.removeEventListener("rivet:posted", add) };
}

export function home(): View {
  const list = postList((cursor) => ({ kind: "home", cursor }), () =>
    empty("It's quiet here", "Follow a few people and their posts will show up on this page.",
      h("a", { class: "button", href: "#/explore/recent" }, "Find people in Explore")));
  const node = h("div", { class: "page" },
    h("header", { class: "bar" }, h("h1", null, "Home"), h("button", { class: "link", onclick: () => list.reload() }, "Refresh")),
    h("button", { class: "prompt", onclick: () => compose() }, "What's on your mind?"), list);
  return { title: "Home", node, ...live(list, (i) => i.post?.reply_to === null) };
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

export function explore(which: string): View {
  const kind = which === "popular" ? "popular" : "recent";
  const list = postList((cursor) => ({ kind, cursor }), () =>
    empty("Nothing here yet", "Be the first to post something.", h("button", { class: "button", onclick: () => compose() }, "Write a post")));
  const node = page("Explore", searchBox(), tabs("Explore", [
    ["Recent", "#/explore/recent", kind === "recent"], ["Popular", "#/explore/popular", kind === "popular"]]), list);
  return { title: "Explore", node, ...live(list, (i) => kind === "recent" && i.post?.reply_to === null) };
}

export const userRow = (user: User, extra?: HTMLElement) =>
  h("div", { class: "user", "data-author": user.handle }, avatar(user),
    h("div", null, h("a", { class: "name stretched", href: `#/u/${user.handle}` }, user.display_name), h("span", { class: "handle" }, `@${user.handle}`)), extra);

export function search(q: string): View {
  const people = loader<Page<User>>({ kind: "search_users", q }, (found) =>
    found.items.length ? found.items.slice(0, 8).map((u) => userRow(u)) : h("p", { class: "hint pad" }, "No handles start with that."), 1);
  const posts = postList((cursor) => ({ kind: "search_posts", q, cursor }), () => empty("No posts found", "Try fewer or different words."));
  return { title: `Search: ${q}`, node: page("Search", searchBox(q), h("h2", { class: "section" }, "People"), people, h("h2", { class: "section" }, "Posts"), posts) };
}
