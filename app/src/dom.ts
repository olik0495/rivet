// Small helpers for building the page. Text always goes in as text nodes, so
// nothing a user writes can become markup.
export type Child = Node | string | number | null | undefined | false | Child[];
type Props = Record<string, unknown>;
import { avatar } from "./format";
import type { User } from "./types";

export function h<K extends keyof HTMLElementTagNameMap>(tag: K, props?: Props | null, ...children: Child[]): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(props ?? {})) {
    if (value === null || value === undefined || value === false) continue;
    if (key.startsWith("on")) el.addEventListener(key.slice(2), value as EventListener);
    else if (key === "class") el.className = String(value);
    else if (["value", "checked", "muted", "loop", "playsInline"].includes(key)) (el as unknown as Props)[key] = value;
    else el.setAttribute(key, value === true ? "" : String(value));
  }
  append(el, children);
  return el;
}

export function append(el: Node, children: Child): void {
  if (Array.isArray(children)) children.forEach((c) => append(el, c));
  else if (children !== null && children !== undefined && children !== false)
    el.appendChild(children instanceof Node ? children : document.createTextNode(String(children)));
}

const SVG = "http://www.w3.org/2000/svg";
export function svg(tag: string, attributes: Record<string, string | number>, ...children: SVGElement[]): SVGElement {
  const el = document.createElementNS(SVG, tag);
  for (const [key, value] of Object.entries(attributes)) el.setAttribute(key, String(value));
  children.forEach((c) => el.appendChild(c));
  return el;
}

// Drawn for Rivet on a 24px grid. The second path is the filled look an icon
// takes on when its screen is open.
const ICONS = {
  home: ["M3.500 10.500 12 3.600l8.500 6.900v8.500a1.700 1.700 0 0 1-1.700 1.700H5.200A1.700 1.700 0 0 1 3.500 19zM9.300 16h5.400",
    "M11.200 2.700a1.300 1.300 0 0 1 1.600 0l8.200 6.600c.4.3.6.7.6 1.200V19a2.700 2.700 0 0 1-2.700 2.700H5.100A2.700 2.700 0 0 1 2.400 19v-8.500c0-.5.2-.9.6-1.200zM9.300 15a1 1 0 0 0 0 2h5.400a1 1 0 0 0 0-2z"],
  explore: ["M10.800 4a6.800 6.800 0 1 1 0 13.600 6.800 6.800 0 0 1 0-13.600zM15.800 15.800l4.700 4.700"],
  clips: ["M7 3.500h10A3.500 3.500 0 0 1 20.500 7v10a3.500 3.500 0 0 1-3.500 3.500H7A3.500 3.500 0 0 1 3.500 17V7A3.500 3.500 0 0 1 7 3.500zM10 8.700v6.600l5.500-3.300z",
    "M7 2.500h10A4.500 4.500 0 0 1 21.500 7v10a4.500 4.500 0 0 1-4.500 4.500H7A4.500 4.500 0 0 1 2.500 17V7A4.500 4.500 0 0 1 7 2.500zM9.500 8.100v7.800a.6.6 0 0 0 .9.500l6.500-3.900a.6.6 0 0 0 0-1l-6.500-3.900a.6.6 0 0 0-.9.500z"],
  settings: ["M4 7.500h8.500M17.500 7.500H20M4 16.500h2.500M11.500 16.500H20M15 5a2.500 2.500 0 1 1 0 5 2.500 2.500 0 0 1 0-5zM9 14a2.500 2.500 0 1 1 0 5 2.500 2.500 0 0 1 0-5z"],
  shield: ["M12 3.500 19 6v5.500c0 4.300-2.900 7.400-7 9-4.100-1.600-7-4.700-7-9V6z"],
  compose: ["M12 5v14M5 12h14"],
  reply: ["M12 3.800c-4.800 0-8.500 3.300-8.500 7.600 0 2.300 1 4.300 2.800 5.700l-.7 3.500 3.900-1.900c.8.2 1.600.3 2.500.3 4.800 0 8.500-3.300 8.500-7.600S16.800 3.800 12 3.800z"],
  repost: ["M4.500 12V9.500a3 3 0 0 1 3-3H19M16 3.500l3 3-3 3M19.500 12v2.500a3 3 0 0 1-3 3H5M8 20.500l-3-3 3-3"],
  like: ["M12 20.300 4.600 13a4.900 4.900 0 0 1 0-7 4.900 4.900 0 0 1 6.900 0l.5.500.5-.500a4.900 4.900 0 0 1 6.900 0 4.900 4.900 0 0 1 0 7z"],
  more: ["M5.500 12h.01M12 12h.01M18.500 12h.01"],
  back: ["M15 4.500 7.500 12l7.500 7.500"],
  up: ["M5 15l7-7 7 7"],
  down: ["M5 9l7 7 7-7"],
  close: ["M5.500 5.500l13 13M18.500 5.500l-13 13"],
  refresh: ["M20 12a8 8 0 1 1-2.500-5.800M20 3.500v4.500h-4.500"],
  play: ["M7.500 5.300v13.400a.8.800 0 0 0 1.200.7l10.800-6.700a.8.800 0 0 0 0-1.400L8.700 4.600a.8.800 0 0 0-1.200.7z"],
  sound: ["M4 9.500v5h3.500L12 18.500v-13L7.500 9.500zM15.500 9a4.200 4.200 0 0 1 0 6M18 6.500a7.800 7.800 0 0 1 0 11"],
  muted: ["M4 9.500v5h3.500L12 18.500v-13L7.500 9.500zM16 9.500l5 5M21 9.500l-5 5"],
  chats: ["M6.500 4.500h11a3 3 0 0 1 3 3v6.500a3 3 0 0 1-3 3h-5.700L7.500 20.500V17h-1a3 3 0 0 1-3-3V7.500a3 3 0 0 1 3-3zM8 9h8M8 12.500h5",
    "M6.500 3.500h11a4 4 0 0 1 4 4v6.500a4 4 0 0 1-4 4h-5.300l-4.100 3.300a1 1 0 0 1-1.600-.8V18a4 4 0 0 1-4-4V7.500a4 4 0 0 1 4-4zM8 8a1 1 0 0 0 0 2h8a1 1 0 0 0 0-2zM8 11.500a1 1 0 0 0 0 2h5a1 1 0 0 0 0-2z"],
  camera: ["M9 5.500 7.700 7.500H5.500a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h13a2 2 0 0 0 2-2v-8a2 2 0 0 0-2-2h-2.200L15 5.500zM12 10a3.200 3.200 0 1 1 0 6.400 3.200 3.200 0 0 1 0-6.400z"],
  photo: ["M7 4h10a3 3 0 0 1 3 3v10a3 3 0 0 1-3 3H7a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3zM4.500 17l4.300-4.500a1.500 1.500 0 0 1 2.200 0l5.500 6M14 14.500l1.500-1.500a1.500 1.500 0 0 1 2.100 0l2.200 2.200M14.800 8.500h.01"],
  flame: ["M12.300 2.500c.7 3.200 5.900 5.700 5.900 11.200a6.200 6.200 0 0 1-12.400 0c0-2.200 1-3.900 2.200-5.200.3 1.300 1 2.200 1.900 2.600-.3-3.300.5-6.500 2.400-8.600z"],
  link: ["M10 14a4 4 0 0 0 5.700 0l3-3A4 4 0 0 0 13 5.300l-1 1M14 10a4 4 0 0 0-5.700 0l-3 3a4 4 0 0 0 5.700 5.700l1-1"],
  sticker: ["M13.500 20.500h-6a4 4 0 0 1-4-4v-9a4 4 0 0 1 4-4h9a4 4 0 0 1 4 4v6zM13.500 20.500v-3a4 4 0 0 1 4-4h3M8.700 9.500h.01M14.300 9.500h.01M8.200 13.200c.8 1 1.900 1.500 3.200 1.500"],
  text: ["M4.500 6h15M4.500 12h15M4.500 18h9"],
  bell: ["M12 3.500a6 6 0 0 1 6 6v3.700l1.700 3.300H4.300L6 13.200V9.500a6 6 0 0 1 6-6zM9.700 19.500a2.500 2.500 0 0 0 4.600 0",
    "M12 2.500a7 7 0 0 1 7 7V13l1.900 3.600a1 1 0 0 1-.9 1.500H4a1 1 0 0 1-.9-1.500L5 13V9.500a7 7 0 0 1 7-7zM9 19.300h6a3.200 3.200 0 0 1-6 0z"],
  eye: ["M2.500 12C4.500 8 8 5.800 12 5.800S19.500 8 21.500 12c-2 4-5.500 6.200-9.500 6.200S4.500 16 2.500 12zM12 9.200a2.800 2.800 0 1 1 0 5.600 2.800 2.800 0 0 1 0-5.600z"],
  send: ["M12 19.500v-15M5.500 11 12 4.500l6.500 6.500"],
} as const;
export type Icon = keyof typeof ICONS;

export const icon = (name: Icon): SVGElement =>
  svg("svg", { viewBox: "0 0 24 24", class: `icon icon-${name}`, "aria-hidden": "true" },
    ...ICONS[name].map((d, i) => svg("path", { d, class: i ? "solid" : "line" })));

/** The logo: a rivet seen from the side, which is also the i in the name. */
export const logo = (): SVGElement => svg("svg", { viewBox: "0 0 48 48", class: "logo", "aria-hidden": "true" },
  svg("circle", { cx: 24, cy: 12, r: 9.5, fill: "#ff4f38" }), svg("rect", { x: 17.5, y: 24.500, width: 13, height: 21, rx: 6.500, fill: "#f7f7f7" }));
export const wordmark = (): HTMLElement => h("span", { class: "wordmark", role: "img", "aria-label": "Rivet" }, "r", h("i", null, "\u0131"), "vet");

/** Runs a click handler with the button disabled until it finishes. */
export function busy(action: (event: Event) => Promise<unknown>) {
  return async (event: Event) => {
    const button = event.currentTarget as HTMLButtonElement;
    if (button.disabled) return;
    button.disabled = true;
    try {
      await action(event);
    } finally {
      button.disabled = false;
    }
  };
}

/** With a link, the message can be opened with a tap. */
export function toast(message: Child, open?: { href: string; user: User }): void {
  const el = open ? h("a", { class: "toast letter", href: open.href }, avatar(open.user), h("div", null, message)) : h("div", { class: "toast" }, message);
  const box = document.getElementById("toasts")!;
  while (box.childElementCount > 2) box.firstElementChild!.remove();
  box.append(el);
  el.addEventListener("click", () => el.remove());
  setTimeout(() => {
    el.classList.add("bye");
    setTimeout(() => el.remove(), 220);
  }, Math.max(4000, Math.min(9000, el.textContent!.length * 70)));
}
