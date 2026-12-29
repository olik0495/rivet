// Photos in posts, and looking at them full size.
import { dialog } from "./dialogs";
import { h, icon } from "./dom";
import { calm } from "./state";
import type { Photo, User } from "./types";

const picture = (photo: Photo, alt: string, lazy = true) => {
  const img = h("img", { src: photo.url, alt, loading: lazy ? "lazy" : "eager", decoding: "async", draggable: "false", referrerpolicy: "no-referrer" });
  img.addEventListener("load", () => img.classList.add("here"));
  img.addEventListener("error", () => img.replaceWith(h("span", { class: "missing" }, icon("photo"), "This photo can't be loaded")));
  return img;
};

/** One photo keeps its shape, within reason. More of them share one frame. */
export function gallery(photos: Photo[], author: User): HTMLElement {
  const box = h("div", { class: "photos", "data-count": photos.length }, photos.map((photo, i) => {
    const name = photos.length > 1 ? `Photo ${i + 1} of ${photos.length} by ${author.display_name}` : `Photo by ${author.display_name}`;
    return h("button", { type: "button", "aria-label": `Open: ${name}`, onclick: () => view(photos, i, author) }, picture(photo, name));
  }));
  if (photos.length === 1) box.style.aspectRatio = String(Math.max(.75, Math.min(1.91, photos[0]!.width / photos[0]!.height)));
  return box;
}

function view(photos: Photo[], start: number, author: User): void {
  const strip = h("div", { class: "strip", tabindex: 0 }, photos.map((p, i) => h("div", null, picture(p, `Photo ${i + 1} by ${author.display_name}`, false))));
  const count = h("p", { class: "place", role: "status" });
  const at = () => Math.round(strip.scrollLeft / Math.max(1, strip.clientWidth));
  const move = (to: number, smooth = true) => strip.scrollTo({ left: to * strip.clientWidth, behavior: smooth && !calm.matches ? "smooth" : "instant" });
  const arrow = (by: number, label: string) => h("button", { class: "round", type: "button", "aria-label": label, onclick: () => move(at() + by) }, icon("back"));
  const [before, after] = [arrow(-1, "Previous photo"), arrow(1, "Next photo")];
  const update = () => {
    count.textContent = photos.length > 1 ? `${at() + 1} / ${photos.length}` : "";
    before.hidden = at() === 0;
    after.hidden = at() >= photos.length - 1;
  };
  strip.addEventListener("scroll", update);
  const el = dialog(`Photo by ${author.display_name}`, [strip, before, after, count], { kind: "viewer" });
  // A tap next to the photo closes it.
  strip.addEventListener("click", (e) => { if ((e.target as Element).tagName !== "IMG") el.close(); });
  el.addEventListener("keydown", (e) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    e.preventDefault();
    move(at() + (e.key === "ArrowLeft" ? -1 : 1));
  });
  move(start, false);
  update();
  strip.focus();
}
