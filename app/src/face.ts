// Choosing a profile picture: pick a photo, move it into the circle, save.
import { asError, setPicture } from "./api";
import { dialog } from "./dialogs";
import { busy, h, toast } from "./dom";
import { redraw } from "./format";
import { remember } from "./pictures";
import { forgetScreens } from "./router";
import { state } from "./state";
import type { Me } from "./types";

/** Something about you changed: put it right everywhere. */
export function updateMe(change: Partial<Me>): void {
  Object.assign(state.me!, change);
  forgetScreens();
  redraw(state.me!);
  document.dispatchEvent(new CustomEvent("rivet:me"));
}

const SIZE = 256; // what gets sent. See crates/types/src/picture.rs.
const MAX_DATA = 64_000;
const VIEW = 560; // the preview, sharp on phones too

export const choosePicture = (done?: () => void): void => choosePhoto((photo) => place(photo, done));

/** Lets the user pick a photo, and hands it over ready to draw. */
export function choosePhoto(then: (photo: HTMLCanvasElement) => void): void {
  document.querySelector(".picture-file")?.remove();
  const input = h("input", { type: "file", accept: "image/*", class: "picture-file", hidden: true, "aria-label": "Choose a picture", onchange: async () => {
    const file = input.files?.[0];
    input.remove();
    if (!file) return;
    let photo: HTMLCanvasElement;
    try { photo = await open(file); }
    catch { toast("That file can't be opened as a picture. Try a JPG or PNG."); return; }
    then(photo);
  } });
  document.body.append(input);
  input.click();
}

/** Reads the photo and makes it a workable size, so dragging stays smooth. */
async function open(file: File): Promise<HTMLCanvasElement> {
  const photo = await createImageBitmap(file);
  const shrink = Math.min(1, 2048 / Math.max(photo.width, photo.height));
  const canvas = h("canvas", { width: Math.max(1, Math.round(photo.width * shrink)), height: Math.max(1, Math.round(photo.height * shrink)) });
  const pen = canvas.getContext("2d")!;
  pen.imageSmoothingQuality = "high";
  pen.drawImage(photo, 0, 0, canvas.width, canvas.height);
  photo.close();
  return canvas;
}

/** A square part of a photo that can be moved and zoomed. See-through parts get
 * the background, if there is one. Says "rivet:moved" when it changed. */
export function cropper(photo: HTMLCanvasElement, background: string | null): { view: HTMLCanvasElement; zoom: HTMLElement; paint(canvas: HTMLCanvasElement): void } {
  const small = Math.min(photo.width, photo.height);
  let zoom = 1, x = photo.width / 2, y = photo.height / 2;
  const view = h("canvas", { width: VIEW, height: VIEW, class: "crop", tabindex: 0, role: "img", "aria-label": "Your picture. Drag it, or use the arrow keys, to move it." });
  const slider = h("input", { type: "range", min: 1, max: 4, step: .01, value: 1, "aria-label": "Zoom", oninput: () => { zoom = Number(slider.value); draw(); } });

  const paint = (canvas: HTMLCanvasElement) => {
    const pen = canvas.getContext("2d")!;
    const half = small / zoom / 2;
    x = Math.max(half, Math.min(photo.width - half, x));
    y = Math.max(half, Math.min(photo.height - half, y));
    pen.clearRect(0, 0, canvas.width, canvas.height);
    if (background) { pen.fillStyle = background; pen.fillRect(0, 0, canvas.width, canvas.height); }
    pen.imageSmoothingQuality = "high";
    pen.drawImage(photo, x - half, y - half, half * 2, half * 2, 0, 0, canvas.width, canvas.height);
  };
  const draw = () => { paint(view); view.dispatchEvent(new Event("rivet:moved")); };
  const setZoom = (to: number) => { zoom = Math.max(1, Math.min(4, to)); slider.value = String(zoom); draw(); };
  /** Photo pixels for each pixel on screen. */
  const scale = () => small / zoom / view.getBoundingClientRect().width;

  const fingers = new Map<number, { x: number; y: number }>();
  const gap = () => { const [a, b] = [...fingers.values()]; return a && b ? Math.hypot(a.x - b.x, a.y - b.y) : 0; };
  view.addEventListener("pointerdown", (e) => { view.setPointerCapture(e.pointerId); fingers.set(e.pointerId, { x: e.clientX, y: e.clientY }); });
  view.addEventListener("pointermove", (e) => {
    const last = fingers.get(e.pointerId);
    if (!last) return;
    const before = gap();
    x -= ((e.clientX - last.x) * scale()) / fingers.size;
    y -= ((e.clientY - last.y) * scale()) / fingers.size;
    fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (before) setZoom((zoom * gap()) / before); else draw();
  });
  for (const end of ["pointerup", "pointercancel"] as const) view.addEventListener(end, (e) => fingers.delete(e.pointerId));
  view.addEventListener("wheel", (e) => { e.preventDefault(); setZoom(zoom * (e.deltaY < 0 ? 1.08 : 1 / 1.08)); }, { passive: false });
  view.addEventListener("keydown", (e) => {
    const [dx, dy] = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key] ?? [0, 0];
    if (!dx && !dy) return;
    e.preventDefault();
    x += dx! * 12 * scale(); y += dy! * 12 * scale();
    draw();
  });

  draw();
  return { view, zoom: h("label", { class: "zoom" }, h("span", null, "Zoom"), slider), paint };
}

function place(photo: HTMLCanvasElement, done?: () => void): void {
  const { view, zoom, paint } = cropper(photo, "#1b1b1d");
  const error = h("p", { class: "error", role: "alert" });
  const el = dialog("Profile picture", [
    view, zoom, error,
    h("div", { class: "row end" }, h("button", { class: "button quiet", onclick: () => el.close() }, "Cancel"),
      h("button", { class: "button", onclick: busy(async () => {
        error.textContent = "";
        const out = h("canvas", { width: SIZE, height: SIZE });
        paint(out);
        const data = [.9, .8, .65, .5, .3].map((quality) => () => out.toDataURL("image/jpeg", quality))
          .reduce((best, make) => (best && best.length <= MAX_DATA ? best : make()), "");
        try {
          const id = await setPicture(data);
          remember(id, data);
          updateMe({ picture: id });
          el.close();
          toast("Profile picture saved.");
          done?.();
        } catch (e) { error.textContent = asError(e).message; }
      }) }, "Save")),
  ]);
}
