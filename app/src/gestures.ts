// What fingers do on a phone: pull down to refresh, and swipe between tabs.
import { h, icon, logo } from "./dom";
import { refreshView, swipeTo } from "./router";

const PULL = 64; // how far down counts, after the resistance
const SWIPE = 64;

export function listenToFingers(view: HTMLElement): void {
  document.querySelector(".pull")?.remove();
  const sign = h("div", { class: "pull", "aria-hidden": "true" }, logo());
  document.body.append(sign);
  let start: { x: number; y: number; t: number; target: Element } | null = null;
  let doing: "pull" | "swipe" | null = null;
  let moved = 0;
  let tabs: HTMLAnchorElement[] = [];
  let at = -1;

  const list = () => view.querySelector<HTMLElement>(".list");
  const off = () => ["clips", "clip", "chat"].includes(document.body.dataset.view ?? "");
  const settle = (el: HTMLElement) => {
    el.classList.add("lets-go");
    el.style.transform = "";
    setTimeout(() => el.classList.remove("lets-go"), 260);
  };

  view.addEventListener("touchstart", (e) => {
    doing = null;
    start = e.touches.length === 1 && !off() ? { x: e.touches[0]!.clientX, y: e.touches[0]!.clientY, t: e.timeStamp, target: e.target as Element } : null;
  }, { passive: true });

  view.addEventListener("touchmove", (e) => {
    if (!start || e.touches.length !== 1) return;
    const [dx, dy] = [e.touches[0]!.clientX - start.x, e.touches[0]!.clientY - start.y];
    if (!doing) {
      if (Math.hypot(dx, dy) < 9) return;
      const free = !start.target.closest("input, textarea, .tray, .menu");
      if (dy > Math.abs(dx) * 1.2 && view.scrollTop <= 0 && !start.target.closest(".menu")) doing = "pull";
      else if (Math.abs(dx) > Math.abs(dy) * 1.5 && free) {
        tabs = [...view.querySelectorAll<HTMLAnchorElement>("nav.tabs a")];
        at = tabs.findIndex((a) => a.hasAttribute("aria-current"));
        if (at < 0) { start = null; return; }
        doing = "swipe";
      } else { start = null; return; }
    }
    if (e.cancelable) e.preventDefault();
    if (doing === "pull") {
      moved = Math.max(0, Math.min(110, dy * .45));
      sign.style.transform = `translate(-50%, ${moved}px) rotate(${moved * 3}deg)`;
      sign.style.opacity = String(Math.min(1, moved / PULL));
      sign.classList.toggle("ready", moved >= PULL);
    } else {
      // At the last tab it only gives a little.
      moved = tabs[at + (dx < 0 ? 1 : -1)] ? dx : dx * .18;
      const el = list();
      if (el) el.style.transform = `translateX(${moved}px)`;
    }
  }, { passive: false });

  const end = (e: TouchEvent) => {
    const was = doing;
    const quick = start && e.timeStamp - start.t < 260 && Math.abs(moved) > 34;
    doing = null;
    start = null;
    if (was === "pull") {
      const go = moved >= PULL && e.type === "touchend";
      sign.classList.add("lets-go");
      sign.classList.toggle("turning", go);
      if (go) sign.style.transform = `translate(-50%, ${PULL}px)`;
      const hide = () => { sign.classList.remove("ready", "turning"); sign.style.transform = ""; sign.style.opacity = "0"; setTimeout(() => sign.classList.remove("lets-go"), 260); };
      if (go) void Promise.all([refreshView(), new Promise((r) => setTimeout(r, 500))]).finally(hide); else hide();
    } else if (was === "swipe") {
      const to = tabs[at + (moved < 0 ? 1 : -1)];
      if (to && e.type === "touchend" && (Math.abs(moved) > SWIPE || quick)) swipeTo(to.getAttribute("href")!.slice(1), moved < 0 ? "next" : "prev");
      else { const el = list(); if (el) settle(el); }
    }
    moved = 0;
  };
  view.addEventListener("touchend", end, { passive: true });
  view.addEventListener("touchcancel", end, { passive: true });
}

/** Swipe a message to the right to answer it. */
export function swipeToReply(lines: HTMLElement, reply: (id: number) => void): void {
  let start: { x: number; y: number; el: HTMLElement } | null = null;
  let going = false;
  let far = 0;
  lines.addEventListener("touchstart", (e) => {
    const el = (e.target as Element).closest<HTMLElement>(".msg[data-message]");
    going = false;
    far = 0;
    start = el && e.touches.length === 1 && Number(el.dataset.message) > 0 ? { x: e.touches[0]!.clientX, y: e.touches[0]!.clientY, el } : null;
  }, { passive: true });
  lines.addEventListener("touchmove", (e) => {
    if (!start) return;
    const [dx, dy] = [e.touches[0]!.clientX - start.x, e.touches[0]!.clientY - start.y];
    if (!going) {
      if (Math.hypot(dx, dy) < 9) return;
      if (dx < Math.abs(dy) * 1.4) { start = null; return; }
      going = true;
      start.el.classList.add("swiped");
      start.el.querySelector(".swipe-sign")?.remove();
      start.el.append(h("i", { class: "swipe-sign", "aria-hidden": "true" }, icon("reply")));
    }
    if (e.cancelable) e.preventDefault();
    const before = far;
    far = Math.max(0, dx < 70 ? dx : 70 + (dx - 70) * .2);
    start.el.style.setProperty("--swipe", `${far}px`);
    start.el.style.setProperty("--far", String(Math.min(1, far / 54)));
    const ready = far >= 54;
    if (ready && before < 54) navigator.vibrate?.(12);
    start.el.classList.toggle("ready", ready);
  }, { passive: false });
  const end = (e: TouchEvent) => {
    if (!start || !going) { start = null; return; }
    const { el } = start;
    start = null;
    el.classList.add("lets-go");
    el.style.setProperty("--swipe", "0px");
    setTimeout(() => { el.classList.remove("swiped", "ready", "lets-go"); el.style.removeProperty("--swipe"); el.style.removeProperty("--far"); el.querySelector(".swipe-sign")?.remove(); }, 240);
    if (far >= 54 && e.type === "touchend") reply(Number(el.dataset.message));
  };
  lines.addEventListener("touchend", end, { passive: true });
  lines.addEventListener("touchcancel", end, { passive: true });
}
