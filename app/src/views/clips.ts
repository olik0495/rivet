import { asError, read } from "../api";
import { comments, compose } from "../dialogs";
import { h, icon } from "../dom";
import { avatar, external, number, rich, time } from "../format";
import { empty, failure, skeleton, staleNote } from "../list";
import { moreMenu, onCopies, repostMenu, toggle, unavailable } from "../post";
import { back, go, type View } from "../router";
import { calm, player } from "../state";
import type { AppError, FeedItem, Page, Post } from "../types";

/** How many clips on each side of the visible one keep their video loaded. */
const NEAR = 1;

interface Clip {
  el: HTMLElement;
  /** `distance` from the clip on screen: 0 plays, others wait or unload. */
  place(distance: number): void;
  toggle(): void;
  setMuted(): void;
  like(): void;
}

/** `start` opens one clip first and carries on with older ones. */
export function clips(start?: number): View {
  const feed = h("div", { class: "clips", tabindex: 0, "aria-label": "Clips. Use the arrow keys to move, space to pause, M for sound." });
  const list: Clip[] = [];
  let active = -1;
  let cursor: number | null = start ?? null;
  let more = true;
  let loading = false;
  let onScreen = true;

  const seen = new IntersectionObserver((entries) => {
    for (const entry of entries)
      if (entry.isIntersecting && entry.intersectionRatio >= 0.6) activate(list.findIndex((c) => c.el === entry.target));
  }, { root: feed, threshold: [0.6] });

  function activate(index: number): void {
    if (index < 0) return;
    active = index;
    arrange();
    if (more && index >= list.length - 4) void load();
  }
  function arrange(): void {
    list.forEach((clip, i) => clip.place(onScreen ? i - active : Infinity));
  }
  function add(item: FeedItem): void {
    if (!item.post?.media || list.some((c) => c.el.dataset.post === String(item.post!.id))) return;
    const clip = drawClip(item.post, () => list.forEach((c) => c.setMuted()), () => move(1));
    list.push(clip);
    feed.insertBefore(clip.el, foot);
    seen.observe(clip.el);
  }
  const foot = h("div", { class: "clips-foot" });
  feed.append(foot);

  async function load(): Promise<void> {
    if (loading) return;
    loading = true;
    if (!list.length) foot.replaceChildren(skeleton(1));
    try {
      if (start && !list.length) {
        const one = await read<{ items: FeedItem[] }>({ kind: "thread", id: start });
        const item = one.data.items.at(-1);
        if (item?.post?.media) add(item); else foot.replaceChildren(unavailable());
        // A video that isn't in Clips is shown by itself.
        if (item?.post?.media?.in_clips === false) { more = false; foot.replaceChildren(); return activate(0); }
      }
      const loaded = await read<Page<FeedItem>>({ kind: "clips", cursor });
      loaded.data.items.forEach(add);
      cursor = loaded.data.next;
      more = cursor !== null && !loaded.stale;
      foot.replaceChildren();
      const note = staleNote(loaded, () => { more = true; cursor = start ?? null; void load(); });
      if (note) foot.append(note);
      if (!list.length) foot.append(empty("No clips yet", "Share the first video.",
        h("button", { class: "button", onclick: () => compose({ clip: true }) }, "Add a clip")));
    } catch (e) {
      foot.replaceChildren(failure(asError(e) as AppError, () => void load()));
      more = false;
    } finally {
      loading = false;
      foot.classList.toggle("full", !!foot.firstChild);
    }
    if (active < 0 && list.length) activate(0);
  }

  function move(by: number): void {
    const next = list[active + by]?.el ?? (by > 0 && foot.firstChild ? foot : null);
    next?.scrollIntoView({ behavior: calm.matches ? "auto" : "smooth" });
  }
  function keys(e: KeyboardEvent): void {
    const target = e.target as HTMLElement;
    if (e.ctrlKey || e.metaKey || e.altKey || target.closest("input, textarea, dialog, .menu")) return;
    const clip = list[active];
    const key = e.key.toLowerCase();
    if (key === "arrowdown" || key === "j") move(1);
    else if (key === "arrowup" || key === "k") move(-1);
    else if (key === " " && !target.closest("button, a")) clip?.toggle();
    else if (key === "m") { player.muted = !player.muted; list.forEach((c) => c.setMuted()); }
    else if (key === "l") clip?.like();
    else return;
    e.preventDefault();
  }
  const added = (e: Event) => { if ((e as CustomEvent<FeedItem>).detail.post?.media?.in_clips) go("/clips"); };
  const hidden = () => { onScreen = !document.hidden; arrange(); };
  const enter = () => {
    onScreen = true;
    list.forEach((c) => c.setMuted());
    document.addEventListener("keydown", keys);
    document.addEventListener("visibilitychange", hidden);
    document.addEventListener("rivet:posted", added);
    if (active >= 0) { list[active]!.el.scrollIntoView(); arrange(); }
  };
  enter();
  void load();
  const node = h("div", { class: "clips-page" }, h("h1", { class: "sr" }, "Clips"),
    start ? h("button", { class: "round clips-back", "aria-label": "Back", onclick: back }, icon("back")) : null,
    h("button", { class: "button quiet clips-add", onclick: () => compose({ clip: true }) }, icon("compose"), "Add clip"), feed,
    h("div", { class: "clips-move" }, h("button", { class: "round", "aria-label": "Previous clip", onclick: () => move(-1) }, icon("up")),
      h("button", { class: "round", "aria-label": "Next clip", onclick: () => move(1) }, icon("down"))));
  return {
    title: "Clips", node, enter,
    leave: () => {
      onScreen = false;
      arrange();
      document.removeEventListener("keydown", keys);
      document.removeEventListener("visibilitychange", hidden);
      document.removeEventListener("rivet:posted", added);
    },
  };
}

function drawClip(post: Post, mutedChanged: () => void, next: () => void): Clip {
  const media = post.media!;
  const video = h("video", { loop: true, playsInline: true, muted: true, preload: "auto", tabindex: -1, disablepictureinpicture: true, "aria-label": `Clip by ${post.author.display_name}` });
  if (media.poster) video.poster = media.poster;
  const progress = h("i", { class: "progress" });
  const problem = h("div", { class: "clip-problem", hidden: true });
  const tap = h("button", { class: "clip-tap", onclick: (e: MouseEvent) => {
    flip();
    // The second tap of a double tap undoes the pause of the first, and likes.
    if (e.detail === 2) love(e);
  } }, icon("play"));
  const actions = h("div");
  const sound = h("button", { class: "sound", onclick: () => { player.muted = !player.muted; mutedChanged(); } });
  const stage = h("div", { class: "stage" }, video, tap, problem,
    h("div", { class: "clip-info" },
      h("div", { class: "byline" }, h("a", { class: "name", href: `#/u/${post.author.handle}` }, `@${post.author.handle}`), time(post.created_at)),
      post.body ? h("p", { class: "body" }, rich(post.body)) : null, sound),
    progress);
  const el = h("section", { class: "clip", "data-post": post.id, "data-author": post.author.handle },
    stage, h("div", { class: "clip-actions" },
      h("a", { class: "face", href: `#/u/${post.author.handle}`, "aria-label": `Profile of ${post.author.display_name}` }, avatar(post.author)), actions,
      h("div", { class: "disc", "aria-hidden": "true" }, avatar(post.author))));
  let state: "far" | "near" | "active" = "far";
  let held = false; // paused by the user

  const button = (name: "like" | "reply" | "repost" | "more", label: string, count: number, run: (b: HTMLElement) => void, on?: boolean) => {
    const b = h("button", { class: `act-${name}`, "aria-label": count ? `${label}, ${count}` : label, title: label, onclick: () => run(b) }, h("i", null, icon(name)), h("span", null, count ? number(count) : ""));
    if (on !== undefined) b.setAttribute("aria-pressed", String(on));
    return b;
  };
  const draw = () => {
    const at = [...actions.children].indexOf(document.activeElement!);
    actions.replaceChildren(
      button("like", "Like", post.likes, () => void toggle(post, "like"), post.liked),
      button("reply", "Comments", post.replies, () => comments(post)),
      button("repost", "Repost", post.reposts + post.quotes, (b) => repostMenu(b, post), post.reposted),
      button("more", "More", 0, (b) => moreMenu(b, post)));
    if (at >= 0) (actions.children[at] as HTMLElement).focus();
  };
  draw();
  onCopies(post, el, draw);

  const showPlaying = () => {
    const playing = !video.paused;
    el.classList.toggle("paused", !playing);
    tap.setAttribute("aria-label", playing ? "Pause" : "Play");
  };
  const play = () => video.play().catch((e: DOMException) => {
    // AbortError only means we moved on before it started.
    if (e.name === "NotAllowedError" && !video.muted) { player.muted = true; mutedChanged(); void video.play().catch(showPlaying); }
  }).then(showPlaying);
  const flip = () => { if (video.paused) { held = false; void play(); } else { held = true; video.pause(); } };
  const love = (at?: MouseEvent) => {
    if (at) {
      const box = stage.getBoundingClientRect();
      const heart = h("div", { class: "burst", "aria-hidden": "true" }, icon("like"));
      heart.style.left = `${at.clientX - box.left}px`;
      heart.style.top = `${at.clientY - box.top}px`;
      setTimeout(() => heart.remove(), 800);
      stage.append(heart);
    }
    if (!post.liked) void toggle(post, "like");
  };
  const setMuted = () => {
    const { muted } = player;
    video.muted = muted;
    sound.setAttribute("aria-label", muted ? "Turn sound on" : "Turn sound off");
    sound.replaceChildren(icon(muted ? "muted" : "sound"), h("span", null, media.credit ?? `Original sound by @${post.author.handle}`));
  };
  setMuted();
  showPlaying();
  video.addEventListener("play", showPlaying);
  video.addEventListener("pause", showPlaying);
  for (const [event, on] of [["waiting", true], ["playing", false], ["canplay", false], ["error", false]] as const)
    video.addEventListener(event, () => el.classList.toggle("buffering", on && state === "active"));
  // Upright videos fill the frame. Wide ones keep their full picture.
  video.addEventListener("loadedmetadata", () => stage.classList.toggle("fill", video.videoHeight > video.videoWidth));
  video.addEventListener("timeupdate", () => { progress.style.transform = `scaleX(${video.duration ? video.currentTime / video.duration : 0})`; });
  video.addEventListener("error", () => {
    if (!video.hasAttribute("src")) return; // unloading, not a failure
    const missing = video.error?.code === MediaError.MEDIA_ERR_DECODE || video.error?.code === MediaError.MEDIA_ERR_SRC_NOT_SUPPORTED;
    problem.replaceChildren(h("strong", null, "This video won't play"),
      h("p", null, missing ? "The file may be gone, or this device can't play its format." : "The site hosting it can't be reached."),
      h("button", { class: "button quiet", onclick: () => { problem.hidden = true; video.load(); void play(); } }, "Try again"),
      h("button", { class: "button quiet", onclick: () => external(media.url) }, "Open in browser"),
      h("button", { class: "link", onclick: next }, "Next clip"));
    problem.hidden = false;
  });

  return {
    el, setMuted, toggle: flip, like: () => void toggle(post, "like"),
    place(distance) {
      const now = distance === 0 ? "active" : Math.abs(distance) <= NEAR ? "near" : "far";
      if (now === state) return;
      state = now;
      if (now === "far") {
        // Dropping the address frees the download and the decoder.
        video.pause();
        video.removeAttribute("src");
        video.load();
        problem.hidden = true;
      } else if (!video.hasAttribute("src")) video.src = media.url;
      if (now === "active") {
        held = calm.matches;
        if (!held) void play();
      } else if (now === "near") {
        video.pause();
        if (video.currentTime) video.currentTime = 0;
      }
    },
  };
}
