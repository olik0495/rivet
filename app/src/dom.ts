// Small helpers for building the page. Text always goes in as text nodes, so
// nothing a user writes can become markup.
export type Child = Node | string | number | null | undefined | false | Child[];
type Props = Record<string, unknown>;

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

// Drawn for Rivet on a 24px grid.
const ICONS = {
  home: "M4 11.5 12 5l8 6.5V20h-5.5v-5h-5v5H4z",
  explore: "M10.5 4a6.5 6.5 0 1 1 0 13 6.5 6.5 0 0 1 0-13zM15.3 15.3 20 20",
  clips: "M7 3.5h10v17H7zM10.5 9v6l4.5-3z",
  profile: "M12 4a4 4 0 1 1 0 8 4 4 0 0 1 0-8zM4.5 20c.8-3.6 3.8-5.5 7.5-5.500s6.7 1.9 7.5 5.5",
  settings: "M4 7h9M17 7h3M4 17h3M11 17h9M15 4.800v4.400M9 14.800v4.4",
  shield: "M12 3.5 19 6v5.500c0 4.3-2.9 7.4-7 9-4.1-1.6-7-4.7-7-9V6z",
  compose: "M12 5v14M5 12h14",
  reply: "M4 5h16v11h-9l-4.5 3.800V16H4z",
  repost: "M7 17V7.500h9M13 4.500l3 3-3 3M17 7v9.500H8M11 19.500l-3-3 3-3",
  like: "M12 4.500a7.5 7.5 0 1 1 0 15 7.5 7.5 0 0 1 0-15zM12 9a3 3 0 1 1 0 6 3 3 0 0 1 0-6z",
  more: "M5.5 12h.01M12 12h.01M18.5 12h.01",
  back: "M19 12H5M11 6l-6 6 6 6",
  close: "M6 6l12 12M18 6 6 18",
  play: "M8 5.500v13l11-6.500z",
  pause: "M8 5.500v13M16 5.500v13",
  sound: "M4 9.500v5h3.500L12 18.500v-13L7.5 9.500zM15.5 9a4.2 4.2 0 0 1 0 6M18 6.500a7.8 7.8 0 0 1 0 11",
  muted: "M4 9.500v5h3.500L12 18.500v-13L7.5 9.500zM16 9.500l5 5M21 9.500l-5 5",
  quote: "M5 6h14v9h-7l-4 3.500V15H5zM9 10.500h6",
} as const;
export type Icon = keyof typeof ICONS;

export const icon = (name: Icon): SVGElement =>
  svg("svg", { viewBox: "0 0 24 24", class: `icon icon-${name}`, "aria-hidden": "true" }, svg("path", { d: ICONS[name] }));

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

export function toast(message: string): void {
  const el = h("div", { class: "toast" }, message);
  const box = document.getElementById("toasts")!;
  while (box.childElementCount > 2) box.firstElementChild!.remove();
  box.append(el);
  setTimeout(() => el.remove(), Math.max(4000, message.length * 70));
}
