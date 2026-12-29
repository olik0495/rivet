// Stickers: turning a picture into one, your own collection, and drawing them.
// A sticker is known by its reference, "id.key". See crates/client/src/sticker.rs.
import { asError, loadSticker, makeSticker, read, removeSticker, saveSticker } from "./api";
import { confirm, dialog } from "./dialogs";
import { busy, h, icon, toast } from "./dom";
import { choosePhoto, cropper } from "./face";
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
const isMine = (reference: string) => owner === state.me?.handle && mine.some((s) => same(s, reference));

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
    ...(!all.length && loaded ? [h("p", { class: "hint" }, "Make your first sticker from a picture, or tap one a friend sent to save it.")] : []));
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
type Shape = "cut" | "round" | "square" | "whole";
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

export function newSticker(done?: (reference: string) => void): void {
  choosePhoto((photo) => {
    let shape: Shape = "cut";
    let line: Point[] = []; // around what's kept, in photo pixels
    let drawing = false;

    const scale = VIEW / Math.max(photo.width, photo.height);
    const [board, pen] = canvas(photo.width * scale, photo.height * scale);
    board.className = "cut-board";
    board.setAttribute("role", "img");
    board.setAttribute("aria-label", "Your picture. Draw around what you want to keep.");
    const crop = cropper(photo, null);
    const stage = h("div", { class: "maker" });
    const hint = h("p", { class: "hint", role: "status" });
    const [preview, brush] = canvas(192);
    preview.className = "sticker-preview";
    preview.setAttribute("role", "img");
    preview.setAttribute("aria-label", "How your sticker will look");
    const edge = h("input", { type: "checkbox", checked: true, onchange: () => update() });
    const error = h("p", { class: "error", role: "alert" });

    const ready = () => shape !== "cut" || (!drawing && line.length > 2);

    const drawBoard = () => {
      pen.clearRect(0, 0, board.width, board.height);
      pen.drawImage(photo, 0, 0, board.width, board.height);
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
      } else {
        const xs = shape === "cut" ? line.map((p) => p.x) : [0, photo.width];
        const ys = shape === "cut" ? line.map((p) => p.y) : [0, photo.height];
        const [left, top] = [Math.min(...xs), Math.min(...ys)];
        const [wide, high] = [Math.max(...xs) - left, Math.max(...ys) - top];
        const fit = room / Math.max(wide, high);
        on.translate((size - wide * fit) / 2, (size - high * fit) / 2);
        on.scale(fit, fit);
        on.translate(-left, -top);
        if (shape === "cut") on.clip(outline(line));
        on.drawImage(photo, 0, 0);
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

    const encode = (): string => {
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
    };

    let soon = 0;
    const update = () => {
      const round = shape === "round" || shape === "square";
      crop.view.classList.toggle("corners", shape === "square");
      if (stage.firstChild !== (round ? crop.view : board)) stage.replaceChildren(round ? crop.view : board);
      crop.zoom.hidden = !round;
      hint.textContent = round ? "Drag the picture to move it." : shape === "whole" ? "The whole picture becomes a sticker."
        : ready() ? "Draw again to change it." : "Draw around what you want to keep.";
      save.disabled = !ready();
      for (const button of shapes.children) button.setAttribute("aria-checked", String((button as HTMLElement).dataset.shape === shape));
      if (!round) drawBoard();
      cancelAnimationFrame(soon);
      soon = requestAnimationFrame(() => { brush.clearRect(0, 0, 192, 192); if (ready()) brush.drawImage(render(192), 0, 0); });
    };

    const at = (e: PointerEvent): Point => {
      const box = board.getBoundingClientRect();
      const inside = (n: number, max: number) => Math.max(0, Math.min(max, n));
      return { x: inside(((e.clientX - box.left) / box.width) * photo.width, photo.width), y: inside(((e.clientY - box.top) / box.height) * photo.height, photo.height) };
    };
    board.addEventListener("pointerdown", (e) => {
      if (shape !== "cut" || !e.isPrimary) return;
      board.setPointerCapture(e.pointerId);
      drawing = true;
      line = [at(e)];
      update();
    });
    board.addEventListener("pointermove", (e) => {
      if (!drawing || !e.isPrimary) return;
      const [p, last] = [at(e), line.at(-1)!];
      if (Math.hypot(p.x - last.x, p.y - last.y) * scale < 4) return;
      line.push(p);
      drawBoard();
    });
    for (const end of ["pointerup", "pointercancel"] as const) board.addEventListener(end, (e) => {
      if (!drawing || !e.isPrimary) return;
      drawing = false;
      const tooSmall = line.length < 3 || area(line) < photo.width * photo.height * .004;
      if (tooSmall) line = [];
      update();
      if (tooSmall) hint.textContent = "Draw a line all the way around it.";
    });
    crop.view.addEventListener("rivet:moved", () => update());

    const shapes = h("div", { class: "shapes", role: "radiogroup", "aria-label": "Shape" },
      ([["cut", "Cut out"], ["round", "Round"], ["square", "Square"], ["whole", "Whole"]] as [Shape, string][]).map(([value, label]) =>
        h("button", { type: "button", role: "radio", "data-shape": value, onclick: () => { shape = value; update(); } }, label)));
    const save = h("button", { class: "button", onclick: busy(async () => {
      error.textContent = "";
      try {
        const made = await makeSticker(encode());
        mine = [made, ...mine];
        owner = state.me!.handle;
        el.close();
        changed();
        if (done) done(made); else toast("Saved to your stickers.");
      } catch (e) { error.textContent = asError(e).message; }
    }) }, done ? "Save and send" : "Save");
    const el = dialog("New sticker", [shapes, stage, crop.zoom, hint,
      h("div", { class: "row" }, preview, h("label", { class: "tick" }, edge, "White edge")), error,
      h("div", { class: "row end" }, h("button", { class: "button quiet", onclick: () => el.close() }, "Cancel"), save)]);
    update();
  });
}
