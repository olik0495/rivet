import { asError, write } from "./api";
import { compose, confirm, menu, report, type MenuItem } from "./dialogs";
import { h, icon, toast, type Icon } from "./dom";
import { avatar, fullTime, number, rich, time } from "./format";
import { inlineVideo, still } from "./inline";
import { gallery } from "./photos";
import { forget, refreshInbox } from "./live";
import { forgetScreens, isKept } from "./router";
import { state } from "./state";
import type { EmbeddedPost, FeedItem, Media, Post, Toggled, User } from "./types";

/** Keeps every copy of a post in step, also on screens you can go back to. */
const copies = new Set<{ post: Post; el: HTMLElement; draw: () => void }>();
export function patch(id: number, change: Partial<Post>): void {
  tidy();
  since.set(id, { ...since.get(id), ...change });
  for (const copy of copies) {
    if (copy.post.id !== id) continue;
    // Drawing again would cut a running animation short.
    const same = Object.entries(change).every(([key, value]) => copy.post[key as keyof Post] === value);
    if (!same) { Object.assign(copy.post, change); copy.draw(); }
  }
}

/** What changed since pages were saved, for showing those again. */
const since = new Map<number, Partial<Post>>();
export function touched({ post }: FeedItem): void {
  if (post) Object.assign(post, since.get(post.id));
}

document.addEventListener("rivet:posted", (e) => {
  const above = (e as CustomEvent<FeedItem>).detail.post?.reply_to;
  const known = [...copies].find((copy) => copy.post.id === above);
  if (known) patch(above!, { replies: known.post.replies + 1 });
});

function tidy(): void {
  for (const copy of copies) if (!copy.el.isConnected && !isKept(copy.el)) copies.delete(copy);
}

export function onCopies(post: Post, el: HTMLElement, draw: () => void): void {
  copies.add({ post, el, draw });
  // Cards are added before they are on screen, so tidy up only after a while.
  if (copies.size % 400 === 0) setTimeout(tidy, 2000);
}

export function removed(id: number): void {
  document.querySelectorAll(`[data-post="${id}"]`).forEach((el) => el.replaceWith(unavailable()));
  forgetScreens();
}

export const unavailable = () => h("div", { class: "unavailable" }, "This post is unavailable.");

export function byline(author: User, created: number, you = false): HTMLElement {
  return h("div", { class: "byline" },
    h("a", { href: `#/u/${author.handle}`, class: "name" }, author.display_name),
    you ? h("span", { class: "tag" }, "You") : null, h("span", { class: "handle" }, `@${author.handle}`), h("span", { class: "handle", "aria-hidden": "true" }, "·"), time(created));
}

/** A clip in a feed plays where it is; inside a quote it's a still picture. */
function clipCard(id: number, media: Media, small = false): HTMLElement {
  const box = h("div", { class: "clip-card" }, small ? still(media) : null,
    h("a", { class: "open", href: `#/clip/${id}`, "aria-label": "Watch this clip" }), h("span", { class: "play" }, icon("play")),
    media.credit ? h("span", { class: "credit" }, media.credit) : null);
  if (!small) inlineVideo(box, media);
  return box;
}

export function embed(post: EmbeddedPost | null): HTMLElement {
  if (!post) return h("div", { class: "embed" }, unavailable());
  return h("div", { class: "embed" }, h("div", { class: "row" }, avatar(post.author), byline(post.author, post.created_at)),
    post.body ? h("p", { class: "body" }, rich(post.body)) : null, post.media ? clipCard(post.id, post.media, true) : null,
    post.photos?.length ? gallery(post.photos, post.author) : null,
    h("a", { class: "cover", href: `#/p/${post.id}`, "aria-label": `Open post by ${post.author.display_name}` }));
}

export async function toggle(post: Post, what: "like" | "repost"): Promise<void> {
  const [flag, count] = what === "like" ? (["liked", "likes"] as const) : (["reposted", "reposts"] as const);
  const on = !post[flag];
  const before = { [flag]: post[flag], [count]: post[count] };
  // Show the change right away and take it back if the server disagrees.
  patch(post.id, { [flag]: on, [count]: post[count] + (on ? 1 : -1) });
  if (on) document.querySelectorAll(`[data-post="${post.id}"] .act-${what}`).forEach((b) => b.classList.add("pop"));
  try {
    const result = await write<Toggled>({ kind: what, id: post.id, on });
    patch(post.id, { [flag]: result.active, [count]: result.count });
    if (what === "repost") toast(on ? "Reposted." : "Repost removed.");
  } catch (e) {
    patch(post.id, before);
    toast(asError(e).message);
  }
}

export function repostMenu(anchor: HTMLElement, post: Post): void {
  menu(anchor, [
    { label: post.reposted ? "Undo repost" : "Repost", run: () => void toggle(post, "repost") },
    { label: "Quote", run: () => compose({ quote: post }) },
  ]);
}

export function moreMenu(anchor: HTMLElement, post: Post): void {
  const mine = post.author.handle === state.me?.handle;
  const items: MenuItem[] = [];
  if (post.body) items.push({ label: "Copy text", run: () => void navigator.clipboard.writeText(post.body).then(() => toast("Copied."), () => toast("Copying isn't available.")) });
  if (mine)
    items.push({ label: "Delete", danger: true, run: () => confirm("Delete this post?", "It disappears for everyone and can't be brought back.", "Delete", async () => {
      await write({ kind: "delete_post", id: post.id }); removed(post.id);
    }) });
  else {
    items.push({ label: "Report", run: () => report({ post_id: post.id }) });
    items.push({ label: `Block @${post.author.handle}`, danger: true, run: () => block(post.author.handle) });
    if (state.me?.is_admin)
      items.push({ label: "Remove as moderator", danger: true, run: () => confirm("Remove this post?", "It will be removed for everyone and logged.", "Remove", async () => {
        await write({ kind: "remove_post", id: post.id }); removed(post.id);
      }) });
  }
  menu(anchor, items);
}

export function block(handle: string, done?: () => void): void {
  confirm(`Block @${handle}?`, "You won't see each other's posts, and any follows between you end. They can tell if they visit your profile.", "Block", async () => {
    await write({ kind: "block", handle, on: true });
    document.querySelectorAll(`[data-author="${handle}"]`).forEach((el) => el.remove());
    forgetScreens();
    forget(handle);
    void refreshInbox();
    toast(`Blocked @${handle}.`);
    done?.();
  });
}

function action(name: Icon, label: string, count: number, run: (button: HTMLElement) => void, pressed?: boolean): HTMLElement {
  const button = h("button", { class: `act act-${name}`, "aria-label": count ? `${label}, ${count}` : label, title: label, onclick: () => run(button) },
    icon(name), count ? h("span", null, number(count)) : null);
  if (pressed !== undefined) button.setAttribute("aria-pressed", String(pressed));
  return button;
}

/** A post as it appears in feeds and threads. `focus` is the large version. */
export function postCard(item: FeedItem, options: { focus?: boolean; threaded?: boolean; /** Inside a conversation. */ nested?: boolean; /** Whom it answers, when the lines don't show it. */ answers?: string } = {}): HTMLElement {
  const by = item.reposted_by
    ? h("div", { class: "reposted" }, icon("repost"), h("a", { href: `#/u/${item.reposted_by.handle}` }, `Reposted by @${item.reposted_by.handle}`))
    : null;
  if (!item.post) return h("article", { class: "post" }, by, unavailable());
  const post = item.post;
  const actions = h("div", { class: "actions" });
  const el = h("article", { class: `post${options.focus ? " focus" : ""}${options.threaded ? " threaded" : ""}${options.nested ? " nested" : ""}`, "data-post": post.id, "data-author": post.author.handle },
    by,
    h("a", { class: "face", href: `#/u/${post.author.handle}`, tabindex: -1, "aria-hidden": "true" }, avatar(post.author)),
    options.focus ? byline(post.author, post.created_at) : null,
    h("div", { class: "content" }, options.focus ? null : byline(post.author, post.created_at, options.nested && post.author.handle === state.me?.handle),
      options.answers ? h("p", { class: "answers" }, "Replying to ", h("a", { href: `#/u/${options.answers}` }, `@${options.answers}`)) : null,
      post.body ? h("p", { class: "body" }, rich(post.body)) : null,
      post.media ? clipCard(post.id, post.media) : null,
      post.photos?.length ? gallery(post.photos, post.author) : null,
      post.quoted ? embed(post.quoted.post) : null,
      options.focus ? h("p", { class: "when" }, fullTime(post.created_at)) : null,
      actions),
    h("button", { class: "act-more", "aria-label": "More", title: "More", onclick: (e: Event) => moreMenu(e.currentTarget as HTMLElement, post) }, icon("more")),
    options.focus ? null : h("a", { class: "cover", href: `#/p/${post.id}`, "aria-label": `Open post by ${post.author.display_name}` }));
  const draw = () => {
    const active = actions.contains(document.activeElement) ? [...actions.children].indexOf(document.activeElement!) : -1;
    actions.replaceChildren(
      action("reply", "Reply", post.replies, () => compose({ reply: post })),
      action("repost", "Repost", post.reposts + post.quotes, (b) => repostMenu(b, post), post.reposted),
      action("like", "Like", post.likes, () => void toggle(post, "like"), post.liked));
    if (active >= 0) (actions.children[active] as HTMLElement).focus();
  };
  draw();
  onCopies(post, el, draw);
  return el;
}
