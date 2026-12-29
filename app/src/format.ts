import { h, svg, type Child } from "./dom";
import { openLink } from "./api";
import { toast } from "./dom";
import { isOnline } from "./live";
import { picture } from "./pictures";
import type { User } from "./types";

const short = new Intl.DateTimeFormat("en", { day: "numeric", month: "short" });
const long = new Intl.DateTimeFormat("en", { dateStyle: "medium", timeStyle: "short" });
const compact = new Intl.NumberFormat("en", { notation: "compact", maximumFractionDigits: 1 });
export const number = (n: number) => compact.format(Math.max(0, n));
export const fullTime = (seconds: number) => long.format(seconds * 1000);

export function time(seconds: number): HTMLElement {
  const age = Date.now() / 1000 - seconds;
  const text =
    age < 60 ? "now" : age < 3600 ? `${Math.floor(age / 60)}m` : age < 86400 ? `${Math.floor(age / 3600)}h`
    : age < 604800 ? `${Math.floor(age / 86400)}d` : short.format(seconds * 1000);
  return h("time", { datetime: new Date(seconds * 1000).toISOString(), title: fullTime(seconds) }, text);
}

const hours = new Intl.DateTimeFormat("en", { timeStyle: "short" });
const weekday = new Intl.DateTimeFormat("en", { weekday: "long" });
const date = new Intl.DateTimeFormat("en", { weekday: "short", day: "numeric", month: "long" });
export const clock = (seconds: number) => hours.format(seconds * 1000);
/** "Today", "Yesterday", a weekday, or the date. */
export function day(seconds: number): string {
  const midnight = new Date(); midnight.setHours(0, 0, 0, 0);
  const then = new Date(seconds * 1000); then.setHours(0, 0, 0, 0);
  const days = Math.round((midnight.getTime() - then.getTime()) / 86400000);
  return days <= 0 ? "Today" : days === 1 ? "Yesterday" : days < 7 ? weekday.format(then) : date.format(then);
}

/** What a link shows: always the real site, written so that look-alike letters
 *  stand out. Empty when the link hides its site behind a login name. */
function linkText(link: string): string {
  const url = URL.canParse(link) ? new URL(link) : null;
  if (!url || url.username || url.password) return "";
  const rest = link.replace(/^https:\/\/[^/?#]*/, "");
  return `${url.host}${rest === "/" ? "" : rest}`.replace(/^(.{40}).+$/, "$1…");
}

/** Text with working links and mentions, built only from safe nodes. */
export function rich(text: string): Child[] {
  const out: Child[] = [];
  let last = 0;
  for (const match of text.matchAll(/https:\/\/[^\s<>"]+|(?<![\w@/])@[a-zA-Z][\w]{2,19}\b/g)) {
    let token = match[0];
    let shown = "";
    if (token.startsWith("https")) {
      token = token.replace(/[.,;:!?)\]}'"]+$/, "");
      shown = linkText(token);
      if (!shown) continue; // stays ordinary text
    }
    out.push(text.slice(last, match.index));
    if (token.startsWith("@")) out.push(h("a", { href: `#/u/${token.slice(1).toLowerCase()}` }, token));
    else
      out.push(h("a", { href: token, rel: "noreferrer", onclick: (e: Event) => { e.preventDefault(); external(token); } },
        shown));
    last = match.index + token.length;
  }
  out.push(text.slice(last));
  return out;
}

export function external(url: string): void {
  openLink(url).catch(() => toast("That link couldn't be opened."));
}

const COLOURS = [["#ff7a4d", "#d3203f"], ["#ffb347", "#e0530f"], ["#36cf9b", "#08655f"], ["#4b9bff", "#2433c4"], ["#9d78ff", "#4919b3"],
  ["#ff7db8", "#b01760"], ["#27c4e6", "#0a4f8a"], ["#a7b0c0", "#414857"], ["#c9d94a", "#4f7d14"], ["#e783ff", "#6f18b8"]] as const;
let drawn = 0;

/** Everyone gets their own colours, worked out from their handle. */
function paint(handle: string): { id: string; fill: SVGElement } {
  let hash = 2166136261;
  for (const c of handle) hash = Math.imul(hash ^ c.charCodeAt(0), 16777619) >>> 0;
  const [from, to] = COLOURS[hash % COLOURS.length]!;
  const id = `paint-${++drawn}`;
  const turn = (hash >>> 8) % 360;
  return { id, fill: svg("linearGradient", { id, gradientTransform: `rotate(${turn} .5 .5)` }, svg("stop", { offset: 0, "stop-color": from }), svg("stop", { offset: 1, "stop-color": to })) };
}

/** Their picture, or a letter on their own colours when they have none. */
export function avatar(user: Pick<User, "handle" | "picture">): SVGElement {
  const { id, fill } = paint(user.handle);
  const letter = svg("text", { x: 24, y: 31.500 });
  letter.textContent = /[a-z]/i.exec(user.handle)?.[0]?.toUpperCase() ?? "·";
  // The dot sits on the edge of the circle and shows only while they're online.
  const dot = svg("g", { class: "dot" }, svg("circle", { class: "wave", cx: 41, cy: 41, r: 6 }), svg("circle", { cx: 41, cy: 41, r: 7 }));
  const plain = svg("g", {}, svg("rect", { width: 48, height: 48, rx: 24, fill: `url(#${id})` }), letter);
  const el = svg("svg", { viewBox: "0 0 48 48", class: `avatar${isOnline(user.handle) ? " online" : ""}`, "data-user": user.handle, "aria-hidden": "true" }, fill, plain, dot);
  const show = (href: string | null, late = false) => {
    if (!href) return;
    // The thin ring keeps a dark picture visible on the black background.
    dot.before(svg("g", { class: late ? "late" : "" }, svg("image", { href, width: 48, height: 48, class: "photo" }), svg("circle", { class: "edge", cx: 24, cy: 24, r: 23.5 })));
    setTimeout(() => plain.remove(), late ? 300 : 0);
  };
  if (user.picture) {
    const found = picture(user.picture);
    if (found instanceof Promise) void found.then((href) => show(href, true)); else show(found);
  }
  return el;
}

/** Draws someone's face again wherever it's on screen. */
export function redraw(user: User): void {
  document.querySelectorAll(`.avatar[data-user="${user.handle}"]`).forEach((el) => el.replaceWith(avatar(user)));
}

/** The wide picture behind a profile, in the same colours. */
export function banner(user: Pick<User, "handle">): SVGElement {
  const { id, fill } = paint(user.handle);
  return svg("svg", { viewBox: "0 0 600 132", class: "banner", preserveAspectRatio: "xMidYMid slice", "aria-hidden": "true" }, fill,
    svg("rect", { width: 600, height: 132, fill: `url(#${id})`, opacity: .55 }),
    ...[0, 1, 2, 3].map((i) => svg("circle", { cx: 430, cy: 150, r: 70 + i * 62, fill: "none", stroke: "#fff", "stroke-opacity": .16 - i * .03, "stroke-width": 30 })));
}

export const plural = (n: number, one: string, many = one + "s") => `${number(n)} ${n === 1 ? one : many}`;
