import { asError, write } from "../api";
import { busy, h, toast } from "../dom";
import { external, time } from "../format";
import { empty, pagedList } from "../list";
import { gallery } from "../photos";
import { page, type View } from "../router";
import type { Report } from "../types";

const DONE = { dismiss: "Report dismissed.", remove_post: "Post removed.", suspend_user: "Account suspended." };

export function moderation(): View {
  const list = pagedList<Report>({
    request: (cursor) => ({ kind: "reports", cursor }), empty: () => empty("All clear", "There are no open reports."),
    draw: (r) => {
      const act = (action: keyof typeof DONE, label: string, danger = false) =>
        h("button", { class: `button ${danger ? "danger" : "quiet"}`, onclick: busy(async () => {
          try { await write({ kind: "resolve_report", id: r.id, action }); toast(DONE[action]); if (action === "dismiss") card.remove(); else list.reload(); }
          catch (e) { toast(asError(e).message); }
        }) }, label);
      const card = h("section", { class: "report" },
        h("p", null, h("strong", null, r.reason.replace("_", " ")), " · ", h("a", { href: `#/u/${r.subject}` }, `@${r.subject}`), r.subject_suspended ? " (suspended)" : "",
          ` · reported by @${r.reporter} · `, time(r.created_at)),
        r.detail ? h("p", { class: "body" }, r.detail) : null,
        r.post_id ? h("div", { class: "embed" }, h("p", { class: "body" }, r.post_body || "(no text)"),
          r.post_media ? h("button", { class: "link", onclick: () => external(r.post_media!) }, "Open video in browser") : null,
          r.post_photos?.length ? gallery(r.post_photos, { handle: r.subject, display_name: `@${r.subject}` }) : null) : null,
        h("div", { class: "row wrap" }, act("dismiss", "Dismiss"), r.post_id ? act("remove_post", "Remove post", true) : null, act("suspend_user", "Suspend account", true)));
      return card;
    },
  });
  return { title: "Moderation", node: page("Moderation", list) };
}
