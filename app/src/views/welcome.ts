import { asError, demoLogin, importKey, login, pickBackup, signup } from "../api";
import { field, PASSWORD_HINT, passwordField } from "../dialogs";
import { busy, h, wordmark } from "../dom";
import { state } from "../state";
import type { Loaded, Me } from "../types";

/** The first screen: make an account, or log in. */
export function welcome(entered: (me: Me) => void, notice?: string): HTMLElement {
  const body = h("div");
  const tabs = h("div", { class: "tabs", role: "tablist" });
  const show = (which: "new" | "existing") => {
    tabs.replaceChildren(
      ...(["new", "existing"] as const).map((t) =>
        h("button", { role: "tab", "aria-selected": String(t === which), onclick: () => show(t) }, t === "new" ? "Sign up" : "Log in")));
    body.replaceChildren(which === "new" ? create(entered) : existing(entered, () => body.replaceChildren(fromFile(entered))));
  };
  show("new");
  return h("main", { class: "welcome" },
    h("section", { class: "pitch" },
      wordmark(), h("h1", null, "Short posts. Tall clips."),
      h("p", null, "No email address, no ads.")),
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

const username = () => h("input", { required: true, maxlength: 21, autocomplete: "username", autocapitalize: "none", spellcheck: "false" });
const password = (autocomplete: string) => h("input", { type: "password", required: true, autocomplete, autocapitalize: "none", spellcheck: "false" });

function create(entered: (me: Me) => void): HTMLElement {
  const name = username();
  const secret = password("new-password");
  const error = h("p", { class: "error", role: "alert" });
  const button = h("button", { class: "button", type: "submit" }, "Create account");
  return h("form", { onsubmit: submit(() => signup(name.value, secret.value), error, button, entered) },
    field("Username", name, "3 to 20 letters, numbers or underscores. It can't be changed later."),
    passwordField("Password", secret, PASSWORD_HINT),
    error, button);
}

function existing(entered: (me: Me) => void, useFile: () => void): HTMLElement {
  const name = username();
  const secret = password("current-password");
  const error = h("p", { class: "error", role: "alert" });
  const button = h("button", { class: "button", type: "submit" }, "Log in");
  return h("form", { onsubmit: submit(() => login(name.value, secret.value), error, button, entered) },
    field("Username", name), passwordField("Password", secret), error, button,
    h("button", { class: "link", type: "button", onclick: useFile }, "Use a backup file instead"));
}

function fromFile(entered: (me: Me) => void): HTMLElement {
  const text = h("textarea", { rows: 4, required: true, spellcheck: "false", placeholder: "Paste the contents of your backup file, or choose the file" });
  const passphrase = h("input", { type: "password", required: true, autocomplete: "off" });
  const error = h("p", { class: "error", role: "alert" });
  const button = h("button", { class: "button", type: "submit" }, "Log in");
  return h("form", { onsubmit: submit(() => importKey(text.value, passphrase.value), error, button, entered) },
    h("p", null, "Choose the backup file you saved, and enter the passphrase you gave it."),
    h("button", { class: "button quiet", type: "button", onclick: busy(async () => {
      try { const file = await pickBackup(); if (file) { text.value = file; passphrase.focus(); } } catch (e) { error.textContent = asError(e).message; }
    }) }, "Choose backup file"),
    field("Backup", text), field("Passphrase", passphrase), error, button);
}
