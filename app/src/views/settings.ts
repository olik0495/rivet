import { asError, checkUpdate, deleteAccount, installUpdate, logout } from "../api";
import { backup, confirm, dialog, field } from "../dialogs";
import { busy, h } from "../dom";
import { external } from "../format";
import { page, type View } from "../router";
import { APP, state } from "../state";
import type { Update } from "../types";

export function updateBanner(update: Update): HTMLElement {
  const text = h("span", null, `${APP} ${update.version} is available.`);
  return h("div", { class: "note update", role: "status" }, text, update.url
    ? h("button", { class: "link", onclick: () => external(update.url!) }, "Download")
    : h("button", { class: "link", onclick: busy(async () => {
        text.textContent = "Downloading the update. Rivet restarts when it's ready.";
        try { await installUpdate(); } catch (e) { text.textContent = asError(e).message; external(state.info.releases_url); }
      }) }, "Install and restart"));
}

function erase(left: () => void): void {
  const handle = h("input", { autocomplete: "off", autocapitalize: "none", spellcheck: "false" });
  const error = h("p", { class: "error", role: "alert" });
  const el = dialog("Delete your account", h("form", {
    onsubmit: async (e: Event) => {
      e.preventDefault();
      try { await deleteAccount(handle.value); el.close(); left(); } catch (err) { error.textContent = asError(err).message; }
    },
  }, h("p", null, "This erases your profile, posts, clips, likes and follows for good. Your key stops working and nobody can reuse your handle."),
    field(`Type ${state.me!.handle} to confirm`, handle), error,
    h("div", { class: "row end" }, h("button", { class: "button danger", type: "submit" }, "Delete my account"))));
}

export function settings(left: () => void): View {
  const result = h("div", { role: "status" });
  const check = h("button", { class: "button quiet", onclick: busy(async () => {
    result.replaceChildren(h("p", { class: "hint" }, "Checking…"));
    try {
      const update = await checkUpdate(true);
      result.replaceChildren(update ? updateBanner(update) : h("p", { class: "hint" }, "You have the latest version."));
    } catch (e) { result.replaceChildren(h("p", { class: "error" }, asError(e).message)); }
  }) }, "Check for updates");
  const section = (title: string, text: string, ...actions: HTMLElement[]) =>
    h("section", { class: "setting" }, h("h2", null, title), h("p", null, text), h("div", { class: "row wrap" }, actions));
  const node = page("Settings",
    section("Key backup", "Save an encrypted copy of your key, to log in on another device or in case this one breaks.", h("button", { class: "button", onclick: () => backup() }, "Back up key")),
    section("Privacy", "Blocked accounts can't see your posts or interact with you.", h("a", { class: "button quiet", href: "#/blocked" }, "Blocked accounts")),
    state.me?.is_admin ? section("Moderation", "Review reports from the community.", h("a", { class: "button quiet", href: "#/moderation" }, "Open reports")) : null,
    section(`${APP} ${state.info.version}`, `Connected to ${state.info.server}. Clips play straight from the sites that host them, and those sites can see your IP address.`, check,
      h("button", { class: "button quiet", onclick: () => external(state.info.repo_url) }, "Source code")), result,
    section("Log out", "This removes your key from this device. Without a backup you can't get back in.",
      h("button", { class: "button quiet", onclick: () => confirm("Log out?", localStorage.getItem("backed-up") === state.me?.handle
        ? "Your key will be removed from this device. Use your backup file to log in again."
        : "You haven't saved a backup from this device. If you have no other copy of your key, this account will be lost for good.", "Log out", async () => { await logout(); left(); }) }, "Log out")),
    section("Delete account", "Erase your account and everything in it.", h("button", { class: "button danger", onclick: () => erase(left) }, "Delete account")));
  return { title: "Settings", node };
}
