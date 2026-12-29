import { asError, checkUpdate, deleteAccount, installUpdate, logout } from "../api";
import { backup, changePassword, confirm, dialog, field } from "../dialogs";
import { busy, h } from "../dom";
import { external } from "../format";
import { page, refresh, type View } from "../router";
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
  }, h("p", null, "This erases your profile, posts, clips, likes and follows for good. Nobody can reuse your username."),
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
  // Unknown (an old saved copy) counts as set: the server decides either way.
  const locked = state.me?.has_password !== false;
  const node = page("Settings",
    section("Password", locked ? "You need it, with your username, to log in on another device." : "Set one to log in on other devices with your username.",
      h("button", { class: locked ? "button quiet" : "button", onclick: () => changePassword(refresh) }, locked ? "Change password" : "Set a password")),
    section("Backup file", "Optional. It lets you back in if you forget your password.", h("button", { class: "button quiet", onclick: () => backup() }, "Save a backup file")),
    section("Privacy", "Blocked accounts can't see your posts or interact with you.", h("a", { class: "button quiet", href: "#/blocked" }, "Blocked accounts")),
    state.me?.is_admin ? section("Moderation", "Review reports from the community.", h("a", { class: "button quiet", href: "#/moderation" }, "Open reports")) : null,
    section(`${APP} ${state.info.version}`, `Connected to ${state.info.server}. Clips play straight from the sites that host them, and those sites can see your IP address.`, check,
      h("button", { class: "button quiet", onclick: () => external(state.info.repo_url) }, "Source code")), result,
    section("Log out", locked ? "You can log in again with your username and password." : "Set a password first, or you can't get back in without a backup file.",
      h("button", { class: "button quiet", onclick: () => confirm("Log out?", locked
        ? `You'll need your username, ${state.me!.handle}, and your password to log in again.`
        : localStorage.getItem("backed-up") === state.me?.handle
        ? "You have no password yet, so you'll need your backup file to log in again."
        : "You have no password yet. If you log out now and have no backup file, this account will be lost for good.", "Log out", async () => { await logout(); left(); }) }, "Log out")),
    section("Delete account", "Erase your account and everything in it.", h("button", { class: "button danger", onclick: () => erase(left) }, "Delete account")));
  return { title: "Settings", node };
}
