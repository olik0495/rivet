import { conversation } from "../conversation";
import { compose } from "../dialogs";
import { h, icon } from "../dom";
import { avatar } from "../format";
import { loader } from "../list";
import { postCard } from "../post";
import { back, type View } from "../router";
import { state } from "../state";
import type { FeedItem } from "../types";

export function thread(id: number): View {
  const replies = conversation(id, () => h("p", { class: "hint pad" }, "No replies yet."));
  const top = loader<{ items: FeedItem[] }>({ kind: "thread", id }, ({ items }) =>
    items.map((item, i) => {
      const last = i === items.length - 1;
      const card = postCard(item, { focus: last && !!item.post, threaded: !last });
      return last && item.post ? [card, h("button", { class: "prompt", onclick: () => compose({ reply: item.post! }) }, avatar(state.me!), `Reply to @${item.post.author.handle}`, h("i", { class: "button", "aria-hidden": "true" }, "Reply"))] : card;
    }), 2);
  const node = h("div", { class: "page" }, h("header", { class: "bar" },
    h("button", { class: "round", "aria-label": "Back", onclick: back }, icon("back")), h("h1", null, "Post")), top, h("h2", { class: "sr" }, "Replies"), replies);
  return { title: "Post", node };
}
