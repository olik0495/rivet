// The column beside the feed on wide windows: search and what's popular.
import { read } from "./api";
import { h, icon } from "./dom";
import { avatar, external, number } from "./format";
import { state } from "./state";
import type { FeedItem, Page, Post } from "./types";
import { searchBox } from "./views/feeds";

const count = (name: "like" | "repost", n: number) => (n ? [icon(name), number(n)] : []);
/** A small picture of what's in the post, if there is one. */
function thumb(post: Post): HTMLElement | null {
  const src = post.photos?.[0]?.url ?? post.media?.poster;
  return src ? h("img", { class: "thumb", src, alt: "", loading: "lazy", referrerpolicy: "no-referrer" }) : null;
}
const FRESH = 10 * 60_000;

export function rail(): { node: HTMLElement; refresh(): void } {
  const list = h("div");
  const wide = matchMedia("(min-width: 1080px)");
  let loaded = 0;
  const node = h("aside", { class: "rail", "aria-label": "Search and popular posts" }, searchBox(),
    h("section", { class: "panel" }, h("h2", null, "Popular now"), list),
    h("p", null, `Rivet ${state.info.version} · `, h("a", { href: state.info.repo_url, onclick: (e: Event) => { e.preventDefault(); external(state.info.repo_url); } }, "Source code")));

  // Only asks the server when the column can be seen, and not on every click.
  const refresh = () => {
    if (!wide.matches || Date.now() - loaded < FRESH) return;
    loaded = Date.now();
    read<Page<FeedItem>>({ kind: "popular" }).then(({ data }) => {
      const posts = data.items.flatMap((i) => (i.post ? [i.post] : [])).slice(0, 5);
      list.replaceChildren(...(posts.length ? posts.map((p) =>
        h("a", { class: "hit", href: `#/p/${p.id}` }, avatar(p.author), h("strong", null, p.author.display_name),
          h("p", null, p.body || (p.photos?.length ? "Photo" : "Clip")),
          thumb(p), h("small", null, ...count("like", p.likes), ...count("repost", p.reposts + p.quotes))))
        : [h("p", { class: "hint" }, "Nothing yet. Posts people like will show up here.")]));
    }, () => { loaded = 0; list.replaceChildren(h("p", { class: "hint" }, "Popular posts can't be loaded right now.")); });
  };
  wide.addEventListener("change", refresh);
  return { node, refresh };
}
