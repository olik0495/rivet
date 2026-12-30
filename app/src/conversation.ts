// Replies with the replies to them right below, joined by lines.
import { asError, read, saved } from "./api";
import { h, type Child } from "./dom";
import { arrive, failure, released, skeleton, staleNote } from "./list";
import { postCard, touched } from "./post";
import { isKept } from "./router";
import type { FeedItem, Page, Post } from "./types";

/** Deeper answers stay on this level and say whom they answer instead. */
const INDENTED = 3;
/** The server sends this many levels, and this many posts at a time. See backend/src/feeds.rs. */
const SENT = 6;
const MOST = 120;
interface Branch { el: HTMLElement; below: HTMLElement; post: Post; level: number }

export interface Conversation extends HTMLElement { add(item: FeedItem): void }

export function conversation(id: number, none: () => Child): Conversation {
  const branches = new Map<number, Branch>();
  const items = h("div", { class: "items" });
  const foot = h("div", { class: "foot" });
  const box = h("div", { class: "list conversation" }, items, foot) as unknown as Conversation;
  let next: number | null = null;
  let loading = false;
  let shown = "";

  function place(item: FeedItem): Branch | null {
    const { post } = item;
    if (!post || branches.has(post.id)) return null;
    const above = branches.get(post.reply_to!);
    const level = above ? above.level + 1 : 0;
    const flat = level > INDENTED;
    const below = h("div", { class: "below" });
    const el = h("div", { class: above ? "branch" : "branch root" }, postCard(item, { nested: true, answers: flat ? above!.post.author.handle : undefined }), below);
    (!above ? items : flat ? above.el.parentElement! : above.below).append(el);
    const branch = { el, below, post, level };
    branches.set(post.id, branch);
    return branch;
  }

  function put(page: FeedItem[], first: boolean): void {
    if (first) { branches.clear(); items.replaceChildren(); }
    let n = 0;
    for (const item of page) {
      const branch = place(item);
      if (branch?.level === 0) arrive(branch.el, first ? n++ : 0);
    }
    // Whatever is deeper than one page goes is a tap away.
    const answered = new Set([...branches.values()].map(({ post }) => post.reply_to));
    for (const { post, level, below } of branches.values())
      if ((level >= SENT || page.length >= MOST - 20) && post.replies && !answered.has(post.id) && !below.childElementCount) below.append(h("a", { class: "deeper", href: `#/p/${post.id}` }, "Show more replies"));
  }

  async function load(): Promise<void> {
    if (loading) return;
    loading = true;
    const cursor = next;
    let done = false;
    if (cursor === null) {
      if (!shown) {
        setTimeout(() => { if (!done && !shown) foot.replaceChildren(skeleton(2)); }, 80);
        saved<Page<FeedItem>>({ kind: "conversation", id, cursor }).then((page) => { if (page?.items.length && !done) { page.items.forEach(touched); shown = JSON.stringify(page.items); put(page.items, true); foot.replaceChildren(); } }, () => {});
      }
    } else foot.replaceChildren(skeleton(1));
    try {
      const loaded = await read<Page<FeedItem>>({ kind: "conversation", id, cursor });
      await released();
      done = true;
      const text = JSON.stringify(loaded.data.items);
      if (cursor !== null || text !== shown) put(loaded.data.items, cursor === null);
      if (cursor === null) shown = text;
      next = loaded.stale ? null : loaded.data.next;
      const note = staleNote(loaded, () => { next = null; void load(); });
      foot.replaceChildren(...(note ? [note] : []));
      if (!branches.size) foot.append(h("div", null, none()));
      if (next !== null) { watch.unobserve(foot); watch.observe(foot); }
    } catch (e) {
      done = true;
      foot.replaceChildren(failure(asError(e), () => void load()));
    } finally { loading = false; }
  }
  const watch = new IntersectionObserver((entries) => { if (entries.some((e) => e.isIntersecting) && next !== null) void load(); }, { rootMargin: "600px" });
  watch.observe(foot);

  box.add = (item) => {
    if (item.post?.reply_to !== id && !branches.has(item.post?.reply_to ?? 0)) return;
    const branch = place(item);
    if (!branch) return;
    if (!foot.querySelector(".note")) foot.replaceChildren();
    arrive(branch.el);
    branch.el.classList.add("found");
    setTimeout(() => branch.el.classList.remove("found"), 1800);
    branch.el.scrollIntoView({ block: "nearest", behavior: "smooth" });
  };
  // Answers written in a dialog on top of this land here too.
  const posted = (e: Event) => {
    if (box.isConnected || isKept(box)) box.add((e as CustomEvent<FeedItem>).detail);
    else document.removeEventListener("rivet:posted", posted);
  };
  document.addEventListener("rivet:posted", posted);
  void load();
  return box;
}
