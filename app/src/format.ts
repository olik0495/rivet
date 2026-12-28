import { h, svg, type Child } from "./dom";
import { openLink } from "./api";
import { toast } from "./dom";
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

const PLATES = ["#8a4b2d", "#2f6b5e", "#4d5f7a", "#7a5a2a", "#5b4a6e", "#3d6a7a", "#7a3f45", "#566b36"];

/** Everyone gets their own rivet pattern, worked out from their handle. */
export function avatar(user: Pick<User, "handle">): SVGElement {
  let hash = 2166136261;
  for (const c of user.handle) hash = Math.imul(hash ^ c.charCodeAt(0), 16777619) >>> 0;
  const plate = PLATES[hash % PLATES.length]!;
  let bits = (hash >>> 3) & 255 || 0b01100110;
  if ((bits & (bits - 1)) === 0) bits |= 0b10010000; // never a single lonely row
  const dots: SVGElement[] = [];
  for (let row = 0; row < 4; row++)
    for (let col = 0; col < 2; col++)
      if (bits & (1 << (row * 2 + col)))
        for (const x of col ? [19, 29] : [9, 39]) dots.push(svg("circle", { cx: x, cy: 9 + row * 10, r: 3.4 }));
  return svg("svg", { viewBox: "0 0 48 48", class: "avatar", "aria-hidden": "true" },
    svg("rect", { width: 48, height: 48, rx: 11, fill: plate }), svg("g", { fill: "#f7ede2" }, ...dots));
}

export const plural = (n: number, one: string, many = one + "s") => `${number(n)} ${n === 1 ? one : many}`;
