import { asError, read, write } from "../api";
import { h, icon, type Child, type Icon } from "../dom";
import { avatar, time } from "../format";
import { empty, pagedList } from "../list";
import { back, page, type View } from "../router";
import type { Activity, ActivityKind } from "../types";

/** How many things happened that you haven't seen yet. */
export let news = 0;
const count = (n: number) => { news = n; document.dispatchEvent(new CustomEvent("rivet:news")); };

let asking = 0;
export async function refreshNews(): Promise<void> {
  const mine = ++asking;
  try {
    const { data } = await read<{ count: number }>({ kind: "unseen" });
    if (mine === asking) count(data.count);
  } catch { /* the number stays as it was */ }
}
export const forgetNews = () => { asking++; news = 0; };

const LOOKS: Record<ActivityKind, [Icon, string]> = {
  like: ["like", "liked your"], reply: ["reply", "replied to your"], quote: ["repost", "quoted your"], repost: ["repost", "reposted your"], follow: ["compose", "followed you"],
};

/** Likes on one post, and follows, come together: "Ada, Bob and 3 others". */
function together(items: Activity[]): Activity[][] {
  const out: Activity[][] = [];
  for (const item of items) {
    const last = out.at(-1);
    const joins = last && ["like", "repost", "follow"].includes(item.kind) && last[0]!.kind === item.kind && last[0]!.post_id === item.post_id && last[0]!.seen === item.seen;
    if (joins) last.push(item); else out.push([item]);
  }
  return out;
}

function row(group: Activity[]): HTMLElement {
  const [one, two] = group as [Activity, Activity?];
  const name = (a: Activity) => h("a", { class: "name above", href: `#/u/${a.user.handle}` }, a.user.display_name);
  const rest = group.length - 2;
  const who: Child[] = [name(one), two ? [rest ? ", " : " and ", name(two)] : null, rest > 0 ? ` and ${rest} ${rest === 1 ? "other" : "others"}` : null];
  const [sign, words] = LOOKS[one.kind];
  const spoken = one.kind === "reply" || one.kind === "quote";
  const what = one.kind === "follow" ? "" : one.is_clip ? " clip" : one.to_reply ? " reply" : " post";
  const to = one.kind === "follow" ? `#/u/${one.user.handle}` : one.is_clip && !spoken ? `#/clip/${one.post_id}` : `#/p/${one.post_id}`;
  return h("div", { class: `event event-${one.kind}${one.seen ? "" : " new"}`, "data-author": one.user.handle },
    h("div", { class: "faces" }, group.slice(0, 2).map((a) => avatar(a.user)), h("i", null, icon(sign))),
    h("div", { class: "what" }, h("p", null, who, ` ${words}${what}`, " ", time(one.created_at)),
      one.text ? h("p", { class: spoken ? "said" : "hint" }, one.text) : null),
    one.image ? h("img", { class: "thumb", src: one.image, alt: "", loading: "lazy", referrerpolicy: "no-referrer" }) : null,
    h("a", { class: "cover", href: to, "aria-label": one.kind === "follow" ? `Open the profile of ${one.user.display_name}` : "Open" }));
}

export function activity(): View {
  let newest = 0;
  const see = () => {
    if (!news || !newest) return;
    count(0);
    write({ kind: "see_activity", last: newest }).catch((e) => { if (asError(e).code === "offline") void refreshNews(); });
  };
  const list = pagedList<Activity[]>({
    request: (cursor) => ({ kind: "activity", cursor }),
    group: (items) => together(items as Activity[]),
    draw: row,
    empty: () => empty("Nothing yet", "When someone likes, answers or shares what you post, or follows you, it shows up here."),
    first: (groups, real) => { if (real) { newest = groups[0]?.[0]?.id ?? 0; if (!document.hidden) see(); } },
  });
  // Only when there's something new, so what was just marked as new stays that way while you look.
  const again = () => { if (news) void list.reload(); };
  const enter = () => { document.addEventListener("rivet:news", again); again(); };
  document.addEventListener("rivet:news", again);
  const node = page("Activity", list);
  node.querySelector(".bar")!.prepend(h("button", { class: "round", "aria-label": "Back", onclick: back }, icon("back")));
  return { title: "Activity", node, enter, leave: () => document.removeEventListener("rivet:news", again), refresh: () => list.reload() };
}
