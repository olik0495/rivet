import { asError, demoLogin, importKey, pickBackup, signup } from "../api";
import { backup, field } from "../dialogs";
import { busy, h } from "../dom";
import { APP, state } from "../state";
import type { Loaded, Me } from "../types";

/** The first screen: make an account, or bring one from another device. */
export function welcome(entered: (me: Me) => void, notice?: string): HTMLElement {
  const body = h("div");
  const tabs = h("div", { class: "tabs", role: "tablist" });
  const show = (which: "new" | "existing") => {
    tabs.replaceChildren(
      ...(["new", "existing"] as const).map((t) =>
        h("button", { role: "tab", "aria-selected": String(t === which), onclick: () => show(t) }, t === "new" ? "Create account" : "I have an account")));
    body.replaceChildren(which === "new" ? create(entered) : existing(entered));
  };
  show("new");
  return h("main", { class: "welcome" },
    h("section", { class: "pitch" },
      h("div", { class: "mark", "aria-hidden": "true" }),
      h("h1", null, APP),
      h("p", null, "Short posts and vertical clips. No passwords, no email address, no ads.")),
    h("section", { class: "plate" },
      notice ? h("p", { class: "note", role: "alert" }, notice) : null, tabs, body,
      state.info.debug
        ? h("p", { class: "demo" }, "Debug build. Demo accounts: ", ["Ada", "Bruno", "Moderator"].map((name, i) =>
            h("button", { class: "link", type: "button", onclick: busy(async (e) => {
              const box = (e.currentTarget as HTMLElement).parentElement!;
              try { entered((await demoLogin(i + 1)).data); } catch (err) { box.append(` ${asError(err).message}`); }
            }) }, name)))
        : null));
}

function submit(form: () => Promise<Loaded<Me> | null>, error: HTMLElement, button: HTMLButtonElement, done: (me: Me) => void) {
  return async (e: Event) => {
    e.preventDefault();
    if (button.disabled) return;
    button.disabled = true;
    error.textContent = "";
    try {
      const loaded = await form();
      if (loaded) done(loaded.data);
    } catch (err) {
      error.textContent = asError(err).message;
    } finally {
      button.disabled = false;
    }
  };
}

function create(entered: (me: Me) => void): HTMLElement {
  const handle = h("input", { required: true, minlength: 3, maxlength: 21, autocomplete: "off", autocapitalize: "none", spellcheck: "false", placeholder: "ada_lovelace" });
  const name = h("input", { required: true, maxlength: 40, autocomplete: "off", placeholder: "Ada Lovelace" });
  const agree = h("input", { type: "checkbox", required: true });
  const error = h("p", { class: "error", role: "alert" });
  const button = h("button", { class: "button", type: "submit" }, "Create account");
  return h("form", {
    onsubmit: submit(() => signup(handle.value, name.value), error, button, (me) => { entered(me); backup(); }),
  },
    field("Handle", handle, "3 to 20 letters, numbers or underscores. It can't be changed later."),
    field("Name", name),
    h("div", { class: "warning" }, h("strong", null, "Your key is your account"),
      h("p", null, "Instead of a password, Rivet makes a secret key and keeps it in this device's protected storage. If you lose the key and have no backup, the account is gone. Nobody can recover it, including us."),
      h("label", { class: "check" }, agree, "I understand, and I'll save a backup")),
    error, button);
}

function existing(entered: (me: Me) => void): HTMLElement {
  const text = h("textarea", { rows: 4, required: true, spellcheck: "false", placeholder: "Paste the contents of your backup file, or choose the file" });
  const passphrase = h("input", { type: "password", required: true, autocomplete: "off" });
  const error = h("p", { class: "error", role: "alert" });
  const button = h("button", { class: "button", type: "submit" }, "Log in");
  return h("form", { onsubmit: submit(() => importKey(text.value, passphrase.value), error, button, entered) },
    h("p", null, "Use the backup file you saved on your other device. The same account can be used on several devices."),
    h("button", { class: "button quiet", type: "button", onclick: busy(async () => {
      try { const file = await pickBackup(); if (file) { text.value = file; passphrase.focus(); } } catch (e) { error.textContent = asError(e).message; }
    }) }, "Choose backup file"),
    field("Backup", text), field("Passphrase", passphrase), error, button);
}
