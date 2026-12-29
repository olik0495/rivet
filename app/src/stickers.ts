// Stickers: turning a picture into one, your own collection, and drawing them.
// A sticker is known by its reference, "id.key". See crates/client/src/sticker.rs.
import { asError, cutOut, loadSticker, makeSticker, read, removeSticker, saveSticker } from "./api";
import { confirm, dialog } from "./dialogs";
import { busy, h, icon, toast } from "./dom";
import { choosePhoto, cropper } from "./face";
import { openPhoto } from "./files";
import { failure } from "./list";
import { state } from "./state";
import type { Page } from "./types";

const drawn = new Map<string, string>();

/** The sticker as a picture. It keeps its place while it loads. */
export function sticker(reference: string): HTMLElement {
  const box = h("span", { class: "sticker", role: "img", "aria-label": "Sticker" });
  const show = (data: string | null) => {
    if (!data) { box.classList.add("gone"); box.replaceChildren(icon("sticker")); box.setAttribute("aria-label", "This sticker is gone"); return; }
    drawn.set(reference, data);
    if (drawn.size > 200) drawn.delete(drawn.keys().next().value!);
    box.replaceChildren(h("img", { src: data, alt: "", draggable: "false" }));
  };
  const known = drawn.get(reference);
  if (known) show(known);
  // Without a connection the place stays empty, and the next screen tries again.
  else loadSticker(reference).then(show, () => box.replaceChildren(icon("sticker")));
  return box;
}

let mine: string[] = [];
let owner = "";
const same = (a: string, b: string) => a.split(".")[0] === b.split(".")[0];
export const isMine = (reference: string) => owner === state.me?.handle && mine.some((s) => same(s, reference));

async function collection(): Promise<string[]> {
  const me = state.me!.handle;
  const { data } = await read<Page<string | null>>({ kind: "stickers" });
  mine = data.items.filter((s): s is string => !!s);
  owner = me;
  return mine;
}
const changed = () => document.dispatchEvent(new CustomEvent("rivet:stickers"));

export async function keep(reference: string): Promise<void> {
  try {
    await saveSticker(reference);
    mine = [reference, ...mine.filter((s) => !same(s, reference))];
    changed();
    toast("Saved to your stickers.");
  } catch (e) { toast(asError(e).message); }
}

function drop(reference: string): void {
  confirm("Remove this sticker?", "It leaves your collection. Chats where it was sent keep it.", "Remove", async () => {
    await removeSticker(reference);
    mine = mine.filter((s) => !same(s, reference));
    changed();
  });
}

/** A sticker from a chat, large, with a button to save it. */
export function openSticker(reference: string): void {
  const actions = h("div", { class: "row end" });
  const draw = () => actions.replaceChildren(isMine(reference)
    ? h("button", { class: "button quiet", onclick: () => { el.close(); drop(reference); } }, "Remove from my stickers")
    : h("button", { class: "button", onclick: busy(async () => { await keep(reference); if (isMine(reference)) el.close(); }) }, "Save to my stickers"));
  const el = dialog("Sticker", [h("div", { class: "sticker-large" }, sticker(reference)), actions]);
  collection().then(draw, draw);
}

/** Your stickers, under the message box. `send` gets the one you tap. */
export function stickerPanel(send: (reference: string) => void): HTMLElement & { toggle(on: boolean): void; draw(): void } {
  let editing = false;
  let loaded = false;
  const grid = h("div", { class: "sticker-grid" });
  const edit = h("button", { class: "link", type: "button", onclick: () => { editing = !editing; draw(); } }, "Edit");
  const add = () => h("button", { class: "sticker-add", type: "button", onclick: () => newSticker(send) }, icon("compose"), "New");
  const draw = () => {
    const all = owner === state.me?.handle ? mine : [];
    if (!all.length) editing = false;
    edit.hidden = !all.length;
    edit.textContent = editing ? "Done" : "Edit";
    panel.classList.toggle("editing", editing);
    grid.replaceChildren(add(), ...all.map((s) => h("button", {
      type: "button", "aria-label": editing ? "Remove sticker" : "Send sticker", onclick: () => { if (editing) drop(s); else send(s); },
    }, sticker(s), editing ? h("i", null, icon("close")) : null)),
    ...(!all.length && loaded ? [h("p", { class: "hint" }, "Make your first sticker from a picture, or tap one a friend sent to save it. You can also paste a sticker, or send one from your phone's keyboard.")] : []));
  };
  const load = () => collection().then(() => { loaded = true; draw(); }, (e) => { if (!mine.length) grid.replaceChildren(failure(asError(e), () => void load())); });
  const panel = h("section", { class: "stickers", "aria-label": "Stickers", hidden: true }, h("header", null, h("h2", null, "Your stickers"), edit), grid);
  const toggle = (on: boolean) => {
    if (on === !panel.hidden) return;
    panel.hidden = !on;
    editing = false;
    if (on) { draw(); void load(); }
  };
  return Object.assign(panel, { toggle, draw });
}

const SIZE = 384; // what gets sent. See crates/types/src/sticker.rs.
const MAX_DATA = 87_000;
const VIEW = 560;
const LOOK = 640; // how large a photo is when the app looks for its subject
type Shape = "smart" | "cut" | "round" | "square" | "whole";
type Point = { x: number; y: number };

const canvas = (width: number, height = width) => {
  const el = h("canvas", { width: Math.max(1, Math.round(width)), height: Math.max(1, Math.round(height)) });
  const pen = el.getContext("2d")!;
  pen.imageSmoothingQuality = "high";
  return [el, pen] as const;
};

/** A smooth closed line through points drawn by hand. */
function outline(points: Point[]): Path2D {
  const path = new Path2D();
  const middle = (a: Point, b: Point) => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });
  const start = middle(points.at(-1)!, points[0]!);
  path.moveTo(start.x, start.y);
  points.forEach((p, i) => { const to = middle(p, points[(i + 1) % points.length]!); path.quadraticCurveTo(p.x, p.y, to.x, to.y); });
  path.closePath();
  return path;
}

const area = (points: Point[]) => Math.abs(points.reduce((sum, p, i) => { const q = points[(i + 1) % points.length]!; return sum + p.x * q.y - q.x * p.y; }, 0)) / 2;

/** Stickers from a keyboard or another app come with a see-through background. */
function seeThrough(photo: HTMLCanvasElement): boolean {
  const [, pen] = canvas(64);
  pen.drawImage(photo, 0, 0, 64, 64);
  const { data } = pen.getImageData(0, 0, 64, 64);
  let clear = 0;
  for (let i = 3; i < data.length; i += 4) if (data[i]! < 128) clear++;
  return clear > 64 * 64 * .02;
}

interface Part { left: number; top: number; width: number; height: number }

/** Where a picture has something in it. */
function bounds(picture: HTMLCanvasElement): Part | null {
  const { width, height } = picture;
  const { data } = picture.getContext("2d")!.getImageData(0, 0, width, height);
  let [left, top, right, bottom] = [width, height, -1, -1];
  for (let y = 0, i = 3; y < height; y++) for (let x = 0; x < width; x++, i += 4) if (data[i]! > 40) {
    if (x < left) left = x;
    if (x > right) right = x;
    if (y < top) top = y;
    bottom = y;
  }
  return right < 0 ? null : { left, top, width: right - left + 1, height: bottom - top + 1 };
}

/** Draws a part of a picture in the middle of a square. */
function centre(on: CanvasRenderingContext2D, size: number, room: number, part: Part): void {
  const fit = room / Math.max(part.width, part.height);
  on.translate((size - part.width * fit) / 2, (size - part.height * fit) / 2);
  on.scale(fit, fit);
  on.translate(-part.left, -part.top);
}

/** The largest version that's small enough to send. */
function encode(render: (size: number) => HTMLCanvasElement): string {
  let data = "";
  for (const size of [SIZE, 288, 224, 160]) {
    const picture = render(size);
    for (const quality of [.9, .75, .5]) {
      data = picture.toDataURL("image/webp", quality);
      if (data.length <= MAX_DATA) return data;
      if (data.startsWith("data:image/png")) break; // this system can't make WebP; only a smaller size helps
    }
  }
  return data;
}

/** A picture that was pasted, or came from a phone's keyboard. A sticker goes
 * out as it is, and anything else can be made into one first. */
export async function fromPicture(file: Blob, send: (reference: string) => void): Promise<void> {
  let photo: HTMLCanvasElement;
  try { photo = await openPhoto(file, 1024); }
  catch { toast("That picture can't be opened."); return; }
  const part = seeThrough(photo) && bounds(photo);
  if (!part) { maker(photo, send); return; }
  try {
    send(await makeSticker(encode((size) => {
      const [out, on] = canvas(size);
      centre(on, size, size - 4, part);
      on.drawImage(photo, 0, 0);
      return out;
    }), false));
  } catch (e) { toast(asError(e).message); }
}

/** What a photo is about, as a picture that's see-through everywhere else. */
async function findSubject(photo: HTMLCanvasElement): Promise<HTMLCanvasElement | null> {
  const shrink = Math.min(1, LOOK / Math.max(photo.width, photo.height));
  const [small, pen] = canvas(photo.width * shrink, photo.height * shrink);
  pen.drawImage(photo, 0, 0, small.width, small.height);
  const pixels = pen.getImageData(0, 0, small.width, small.height);
  let rgb = "";
  for (let i = 0; i < pixels.data.length; i += 4) rgb += String.fromCharCode(pixels.data[i]!, pixels.data[i + 1]!, pixels.data[i + 2]!);
  const found = await cutOut(btoa(rgb), small.width, small.height);
  if (!found) return null;
  const keep = atob(found);
  for (let i = 0; i < keep.length; i++) pixels.data[i * 4 + 3] = keep.charCodeAt(i);
  pen.putImageData(pixels, 0, 0);
  return small;
}

export const newSticker = (done?: (reference: string) => void): void => choosePhoto((photo) => maker(photo, done));

function maker(photo: HTMLCanvasElement, done?: (reference: string) => void): void {
  const ready = seeThrough(photo);
  let shape: Shape = ready ? "whole" : "smart";
  let line: Point[] = []; // around what's kept, in photo pixels
  let drawing = false;
  let mask: HTMLCanvasElement | null = null; // what the app found, touched up by hand
  let kept: HTMLCanvasElement | null = null; // the photo with only that part
  let part: Part | null = null;
  let brush: "erase" | "back" = "erase";
  const before: HTMLCanvasElement[] = [];

  const scale = VIEW / Math.max(photo.width, photo.height);
  const [board, pen] = canvas(photo.width * scale, photo.height * scale);
  board.className = "cut-board";
  board.setAttribute("role", "img");
  const crop = cropper(photo, null);
  const stage = h("div", { class: "maker" });
  const hint = h("p", { class: "hint", role: "status" });
  const [preview, paper] = canvas(192);
  preview.className = "sticker-preview";
  preview.setAttribute("role", "img");
  preview.setAttribute("aria-label", "How your sticker will look");
  const edge = h("input", { type: "checkbox", checked: !ready, onchange: () => update() });
  const error = h("p", { class: "error", role: "alert" });

  const usable = () => shape === "smart" ? !!part : shape !== "cut" || (!drawing && line.length > 2);

  const copy = (from: HTMLCanvasElement) => { const [to, on] = canvas(from.width, from.height); on.drawImage(from, 0, 0); return to; };
  const cutKept = () => {
    if (!mask) return;
    const shrink = Math.min(1, 1024 / Math.max(photo.width, photo.height));
    const [out, on] = canvas(photo.width * shrink, photo.height * shrink);
    on.drawImage(photo, 0, 0, out.width, out.height);
    on.globalCompositeOperation = "destination-in";
    on.drawImage(mask, 0, 0, out.width, out.height);
    kept = out;
    part = bounds(out);
  };

  const drawBoard = () => {
    pen.clearRect(0, 0, board.width, board.height);
    pen.drawImage(photo, 0, 0, board.width, board.height);
    if (shape === "smart" && mask) {
      const [shade, on] = canvas(board.width, board.height);
      on.fillStyle = "#000c";
      on.fillRect(0, 0, shade.width, shade.height);
      on.globalCompositeOperation = "destination-out";
      on.drawImage(mask, 0, 0, shade.width, shade.height);
      pen.drawImage(shade, 0, 0);
    }
    if (shape !== "cut" || line.length < 2) return;
    pen.save();
    pen.scale(scale, scale);
    const path = drawing ? new Path2D() : outline(line);
    if (drawing) line.forEach((p, i) => (i ? path.lineTo(p.x, p.y) : path.moveTo(p.x, p.y)));
    else {
      const around = new Path2D();
      around.rect(0, 0, photo.width, photo.height);
      around.addPath(path);
      pen.fillStyle = "#000b";
      pen.fill(around, "evenodd");
    }
    pen.lineWidth = 5 / scale;
    pen.lineJoin = pen.lineCap = "round";
    pen.strokeStyle = "#fff";
    pen.stroke(path);
    pen.restore();
  };

  /** The finished sticker, without the parts around it. */
  const render = (size: number): HTMLCanvasElement => {
    const rim = edge.checked ? size * .026 : 0;
    const room = size - 2 * (rim + 2);
    const [cut, on] = canvas(size);
    if (shape === "round" || shape === "square") {
      const [inner] = canvas(room);
      crop.paint(inner);
      on.beginPath();
      on.roundRect((size - room) / 2, (size - room) / 2, room, room, shape === "round" ? room / 2 : room * .16);
      on.clip();
      on.drawImage(inner, (size - room) / 2, (size - room) / 2, room, room);
    } else if (shape === "cut") {
      const [xs, ys] = [line.map((p) => p.x), line.map((p) => p.y)];
      const [left, top] = [Math.min(...xs), Math.min(...ys)];
      centre(on, size, room, { left, top, width: Math.max(...xs) - left, height: Math.max(...ys) - top });
      on.clip(outline(line));
      on.drawImage(photo, 0, 0);
    } else {
      const picture = shape === "smart" ? kept! : photo;
      centre(on, size, room, (shape === "smart" ? part : ready ? bounds(photo) : null) ?? { left: 0, top: 0, width: picture.width, height: picture.height });
      on.drawImage(picture, 0, 0);
    }
    if (!rim) return cut;
    // The edge: a white copy, moved around in a circle behind the picture.
    const [white, paint] = canvas(size);
    paint.drawImage(cut, 0, 0);
    paint.globalCompositeOperation = "source-in";
    paint.fillStyle = "#fff";
    paint.fillRect(0, 0, size, size);
    const [out, ink] = canvas(size);
    for (let i = 0; i < 32; i++) ink.drawImage(white, Math.cos((i / 16) * Math.PI) * rim, Math.sin((i / 16) * Math.PI) * rim);
    ink.drawImage(cut, 0, 0);
    return out;
  };

  let soon = 0;
  let looking = false;
  let note = ""; // why there's no smart cut-out
  const update = () => {
    const round = shape === "round" || shape === "square";
    crop.view.classList.toggle("corners", shape === "square");
    if (stage.firstChild !== (round ? crop.view : board)) stage.replaceChildren(round ? crop.view : board);
    stage.classList.toggle("looking", looking && shape === "smart");
    crop.zoom.hidden = !round;
    board.setAttribute("aria-label", shape === "cut" ? "Your picture. Draw around what you want to keep." : "Your picture");
    hint.textContent = round ? "Drag the picture to move it." : shape === "whole" ? "The whole picture becomes a sticker."
      : shape === "smart" ? (looking ? "Finding what to cut out…" : !part ? "Nothing is left. Tap Undo." : brush === "erase" ? "Is there too much? Rub it out with your finger or mouse." : "Is something missing? Rub over it to bring it back.")
        : usable() ? "Draw again to change it." : `${note} Draw around what you want to keep.`.trim();
    save.disabled = !usable();
    for (const button of shapes.children) button.setAttribute("aria-checked", String((button as HTMLElement).dataset.shape === shape));
    tools.hidden = shape !== "smart" || !mask;
    tools.querySelectorAll("[data-brush]").forEach((b) => b.setAttribute("aria-pressed", String((b as HTMLElement).dataset.brush === brush)));
    undo.disabled = !before.length;
    if (!round) drawBoard();
    cancelAnimationFrame(soon);
    soon = requestAnimationFrame(() => { paper.clearRect(0, 0, 192, 192); if (usable()) paper.drawImage(render(192), 0, 0); });
  };

  const look = async () => {
    if (looking || mask) return;
    looking = true;
    update();
    try {
      mask = await findSubject(photo);
      if (mask) cutKept();
      if (!part) { mask = null; note = "Nothing stands out in this picture."; }
    } catch (e) { note = "The app couldn't cut this out by itself."; console.warn(asError(e).message); }
    looking = false;
    if (!mask && shape === "smart") shape = "cut";
    update();
  };

  const at = (e: PointerEvent): Point => {
    const box = board.getBoundingClientRect();
    const inside = (n: number, max: number) => Math.max(0, Math.min(max, n));
    return { x: inside(((e.clientX - box.left) / box.width) * photo.width, photo.width), y: inside(((e.clientY - box.top) / box.height) * photo.height, photo.height) };
  };
  const rub = (from: Point, to: Point) => {
    if (!mask) return;
    const small = mask.width / photo.width;
    const on = mask.getContext("2d")!;
    on.save();
    on.globalCompositeOperation = brush === "erase" ? "destination-out" : "source-over";
    on.lineWidth = Math.max(mask.width, mask.height) * .06;
    on.lineCap = "round";
    on.beginPath();
    on.moveTo(from.x * small, from.y * small);
    on.lineTo(to.x * small + .01, to.y * small);
    on.stroke();
    on.restore();
    drawBoard();
  };
  board.addEventListener("pointerdown", (e) => {
    if (!e.isPrimary || (shape !== "cut" && !(shape === "smart" && mask))) return;
    board.setPointerCapture(e.pointerId);
    drawing = true;
    const here = at(e);
    if (shape === "smart") {
      before.push(copy(mask!));
      if (before.length > 12) before.shift();
      last = here;
      rub(here, here);
      return;
    }
    line = [here];
    update();
  });
  let last: Point = { x: 0, y: 0 };
  board.addEventListener("pointermove", (e) => {
    if (!drawing || !e.isPrimary) return;
    const p = at(e);
    if (shape === "smart") { rub(last, p); last = p; return; }
    const end = line.at(-1)!;
    if (Math.hypot(p.x - end.x, p.y - end.y) * scale < 4) return;
    line.push(p);
    drawBoard();
  });
  for (const end of ["pointerup", "pointercancel"] as const) board.addEventListener(end, (e) => {
    if (!drawing || !e.isPrimary) return;
    drawing = false;
    if (shape === "smart") { cutKept(); update(); return; }
    const tooSmall = line.length < 3 || area(line) < photo.width * photo.height * .004;
    if (tooSmall) line = [];
    update();
    if (tooSmall) hint.textContent = "Draw a line all the way around it.";
  });
  crop.view.addEventListener("rivet:moved", () => update());

  const undo = h("button", { type: "button", onclick: () => { const was = before.pop(); if (was) { mask = was; cutKept(); update(); } } }, "Undo");
  const tools = h("div", { class: "touch-up", role: "group", "aria-label": "Touch up", hidden: true },
    ([["erase", "Erase"], ["back", "Bring back"]] as const).map(([value, label]) =>
      h("button", { type: "button", "data-brush": value, onclick: () => { brush = value; update(); } }, label)), undo);
  const shapes = h("div", { class: "shapes", role: "radiogroup", "aria-label": "Shape" },
    ([["smart", "Smart"], ["cut", "Draw"], ["round", "Round"], ["square", "Square"], ["whole", "Whole"]] as [Shape, string][]).map(([value, label]) =>
      h("button", { type: "button", role: "radio", "data-shape": value, onclick: () => { shape = value; update(); if (value === "smart") void look(); } }, label)));
  const save = h("button", { class: "button", onclick: busy(async () => {
    error.textContent = "";
    try {
      const made = await makeSticker(encode(render));
      mine = [made, ...mine];
      owner = state.me!.handle;
      el.close();
      changed();
      if (done) done(made); else toast("Saved to your stickers.");
    } catch (e) { error.textContent = asError(e).message; }
  }) }, done ? "Save and send" : "Save");
  const el = dialog("New sticker", [shapes, stage, tools, crop.zoom, hint,
    h("div", { class: "row" }, preview, h("label", { class: "tick" }, edge, "White edge")), error,
    h("div", { class: "row end" }, h("button", { class: "button quiet", onclick: () => el.close() }, "Cancel"), save)]);
  update();
  if (shape === "smart") void look();
}
