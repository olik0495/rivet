// Videos inside feeds. The one most in view plays, muted unless the user turned
// sound on. Everything off screen drops its address, which frees the download.
import { h, icon } from "./dom";
import { calm, player } from "./state";
import type { Media } from "./types";

interface Item { box: HTMLElement; video: HTMLVideoElement; url: string; seen: number; mute: HTMLElement }
const items = new Map<Element, Item>();
let playing: Item | null = null;

const watch = new IntersectionObserver((entries) => {
  for (const e of entries) {
    const item = items.get(e.target);
    if (!item) continue;
    item.seen = e.isIntersecting ? e.intersectionRatio : 0;
    if (item.seen > 0 && !item.video.hasAttribute("src")) { item.video.preload = "metadata"; item.video.src = item.url; }
    if (item.seen === 0) {
      stop(item);
      if (item.video.hasAttribute("src")) { item.video.removeAttribute("src"); item.video.load(); }
    }
  }
  choose();
}, { threshold: [0, 0.25, 0.5, 0.75, 1] });

function stop(item: Item): void {
  item.video.pause();
  item.box.classList.remove("playing");
  if (playing === item) playing = null;
}

function choose(): void {
  let best: Item | null = null;
  if (!document.hidden && !calm.matches)
    for (const item of items.values()) if (item.seen >= 0.5 && item.seen > (best?.seen ?? 0)) best = item;
  if (best === playing) return;
  if (playing) stop(playing);
  playing = best;
  if (best) void best.video.play().catch(() => {});
}
document.addEventListener("visibilitychange", choose);

function show(item: Item): void {
  item.video.muted = player.muted;
  item.mute.replaceChildren(icon(player.muted ? "muted" : "sound"));
  item.mute.setAttribute("aria-label", player.muted ? "Turn sound on" : "Turn sound off");
}

export function inlineVideo(box: HTMLElement, media: Media): void {
  const video = h("video", { loop: true, playsInline: true, muted: true, tabindex: -1, disablepictureinpicture: true, "aria-hidden": "true" });
  if (media.poster) video.poster = media.poster;
  const mute = h("button", { class: "mute", onclick: () => { player.muted = !player.muted; items.forEach(show); } });
  const item: Item = { box, video, url: media.url, seen: 0, mute };
  video.addEventListener("playing", () => box.classList.add("playing"));
  box.prepend(video);
  box.append(mute);
  // Forget videos of screens that are long gone.
  if (items.size > 200) for (const [el] of items) if (!el.isConnected) { watch.unobserve(el); items.delete(el); }
  items.set(box, item);
  show(item);
  watch.observe(box);
}

/** A still picture of a clip, for grids: its cover, or else its first frame. */
const stills = new IntersectionObserver((entries) => {
  for (const e of entries) {
    const video = e.target as HTMLVideoElement;
    if (e.isIntersecting && !video.hasAttribute("src")) video.src = `${video.dataset.url}#t=0.1`;
    else if (!e.isIntersecting && video.hasAttribute("src")) { video.removeAttribute("src"); video.load(); }
  }
}, { rootMargin: "200px" });
export function still(media: Media): HTMLElement {
  if (media.poster) return h("img", { src: media.poster, alt: "", loading: "lazy", referrerpolicy: "no-referrer" });
  const video = h("video", { muted: true, playsInline: true, preload: "metadata", tabindex: -1, "aria-hidden": "true", "data-url": media.url });
  stills.observe(video);
  return video;
}
