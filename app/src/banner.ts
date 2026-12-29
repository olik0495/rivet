// The wide picture on top of a profile: a photo, or one of these designs.
import { asError, fileDrop, uploadBanner, write } from "./api";
import { dialog } from "./dialogs";
import { busy, h, icon, svg, toast } from "./dom";
import { choosePhoto, cropper } from "./face";
import { hand, pack } from "./files";
import { colours } from "./format";
import { refresh } from "./router";
import type { Banner, User } from "./types";

const W = 600, H = 200;
const range = (n: number) => Array.from({ length: n }, (_, i) => i);
const white = (opacity: number) => ({ fill: "#fff", "fill-opacity": opacity });
const line = (opacity: number, width: number) => ({ fill: "none", stroke: "#fff", "stroke-opacity": opacity, "stroke-width": width });
type Draw = () => SVGElement[];

const rings: Draw = () => range(5).map((i) => svg("circle", { cx: 440, cy: 210, r: 70 + i * 64, ...line(.17 - i * .03, 30) }));
const waves: Draw = () => range(4).map((i) => {
  const y = 70 + i * 36;
  return svg("path", { d: `M0 ${y} C 110 ${y - 62} 190 ${y + 52} 310 ${y} S 500 ${y - 58} 600 ${y} V 200 H 0 Z`, ...white(.09) });
});
const dots: Draw = () => range(9).flatMap((row) => range(26).map((col) =>
  svg("circle", { cx: col * 24 + (row % 2) * 12, cy: row * 24 + 4, r: 1.2 + (col / 26) * 6.5, ...white(.16) })));
const beams: Draw = () => range(7).map((i) => svg("path", { d: `M${120 + i * 84} 0 h${18 + i * 5} l-130 200 h-${18 + i * 5} z`, ...white(.05 + i * .017) }));
const hills: Draw = () => [svg("circle", { cx: 440, cy: 92, r: 44, ...white(.75) }), svg("circle", { cx: 440, cy: 92, r: 70, ...white(.14) }),
  svg("path", { d: "M0 150 L90 96 170 140 270 74 380 146 470 108 600 160 V200 H0Z", fill: "#000", "fill-opacity": .24 }),
  svg("path", { d: "M0 178 L120 136 230 176 340 128 450 180 540 150 600 172 V200 H0Z", fill: "#000", "fill-opacity": .36 })];
const stars: Draw = () => range(70).map((i) => svg("circle", { cx: (i * 137.5) % W, cy: (i * 61.8 + (i % 7) * 9) % H, r: .7 + (i % 5) * .5, ...white(.35 + (i % 4) * .18) }));
const tiles: Draw = () => range(4).flatMap((row) => range(12).flatMap((col) => {
  const k = (row * 5 + col * 3) % 4;
  return k === 3 ? [] : [svg("path", { d: `M${col * 50} ${row * 50 + 50} v-50 ${k === 1 ? "a50 50 0 0 1 50 50" : k === 2 ? "h50" : "l50 50"} z`, ...white(.05 + k * .045) })];
}));

const LOOKS: { name: string; colours: readonly [string, string]; draw: Draw }[] = [
  { name: "Ember rings", colours: ["#ff7a4d", "#a3122f"], draw: rings },
  { name: "Ocean waves", colours: ["#2bc6d9", "#0b3f8f"], draw: waves },
  { name: "Night sky", colours: ["#2a2f7a", "#090a1c"], draw: stars },
  { name: "Sunset hills", colours: ["#ff9f5a", "#c22a68"], draw: hills },
  { name: "Violet dots", colours: ["#a06bff", "#3a159c"], draw: dots },
  { name: "Mint tiles", colours: ["#3fdca4", "#0b5d63"], draw: tiles },
  { name: "Gold beams", colours: ["#ffc24b", "#b3480c"], draw: beams },
  { name: "Rose waves", colours: ["#ff8fc0", "#99174f"], draw: waves },
  { name: "Graphite rings", colours: ["#5c6270", "#15171c"], draw: rings },
  { name: "Forest hills", colours: ["#a8d65c", "#17603c"], draw: hills },
  { name: "Electric tiles", colours: ["#4f8dff", "#3414a8"], draw: tiles },
  { name: "Berry beams", colours: ["#d46bff", "#5a0f7c"], draw: beams },
];

let drawn = 0;
function design([from, to]: readonly [string, string], draw: Draw): SVGElement {
  const id = `look-${++drawn}`;
  return svg("svg", { viewBox: `0 0 ${W} ${H}`, class: "banner", preserveAspectRatio: "xMidYMid slice", "aria-hidden": "true" },
    svg("linearGradient", { id, x1: 0, y1: 0, x2: 1, y2: 1 }, svg("stop", { offset: 0, "stop-color": from }), svg("stop", { offset: 1, "stop-color": to })),
    svg("rect", { width: W, height: H, fill: `url(#${id})` }), ...draw());
}

/** Without a choice of their own, everyone gets their own colours. */
export function banner(user: Pick<User, "handle"> & { banner?: Banner | null }): Element {
  const chosen = user.banner;
  const plain = () => design(colours(user.handle), rings);
  if (chosen && "url" in chosen) {
    const img = h("img", { src: chosen.url, class: "banner", alt: "", draggable: "false", referrerpolicy: "no-referrer" });
    img.addEventListener("error", () => img.replaceWith(plain()));
    return img;
  }
  const look = chosen && LOOKS[chosen.look];
  return look ? design(look.colours, look.draw) : plain();
}

export function changeBanner(user: Pick<User, "handle"> & { banner?: Banner | null }): void {
  const error = h("p", { class: "error", role: "alert" });
  const now = user.banner;
  const save = (run: () => Promise<unknown>) => busy(async () => {
    error.textContent = "";
    try { await run(); el.close(); toast("Banner saved."); refresh(); } catch (e) { error.textContent = asError(e).message; }
  });
  const option = (name: string, art: Element, on: boolean, run: () => Promise<unknown>) =>
    h("button", { type: "button", class: "look", "aria-label": name, title: name, "aria-pressed": on ? "true" : "false", onclick: save(run) }, art);
  const el = dialog("Change banner", [
    h("button", { class: "button", type: "button", onclick: () => choosePhoto((photo) => { el.close(); place(photo); }) }, icon("photo"), "Use a photo"),
    h("p", { class: "hint" }, "Or pick a design:"),
    h("div", { class: "looks" },
      option("Your own colours", banner({ handle: user.handle }), !now, () => write({ kind: "remove_banner" })),
      LOOKS.map((l, look) => option(l.name, design(l.colours, l.draw), !!now && "look" in now && now.look === look, () => write({ kind: "banner_look", look })))),
    error], { kind: "wide" });
}

function place(photo: HTMLCanvasElement): void {
  const { view, zoom, paint } = cropper(photo, "#1b1b1d", 3);
  view.classList.add("corners");
  const error = h("p", { class: "error", role: "alert" });
  const bar = h("progress", { max: 1, value: 0, hidden: true });
  let id: number | null = null;
  const el = dialog("Your banner", [view, h("p", { class: "hint" }, "Drag the picture to move it. Everyone on Rivet can see it."), zoom, bar, error,
    h("div", { class: "row end" }, h("button", { class: "button quiet", onclick: () => el.close() }, "Cancel"),
      h("button", { class: "button", onclick: busy(async () => {
        error.textContent = "";
        const out = h("canvas", { width: 1500, height: 500 });
        paint(out);
        try {
          id = await hand((await pack(out)).blob);
          bar.hidden = false;
          await uploadBanner(id, (part) => { bar.value = part; });
          el.close();
          toast("Banner saved.");
          refresh();
        } catch (e) { error.textContent = asError(e).message; }
        finally { bar.hidden = true; if (id !== null) void fileDrop([id]); id = null; }
      }) }, "Save"))], { kind: "wide", onclose: () => { if (id !== null) void fileDrop([id]); } });
}
