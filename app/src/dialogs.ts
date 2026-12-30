import { acceptUsername, asError, checkClip, exportKey, fileDrop, setPassword, share, write } from "./api";
import { busy, h, icon, svg, toast, type Child } from "./dom";
import { choose, hand, preparePhoto, prepareVideo, type Picture, type Video } from "./files";
import { avatar } from "./format";
import { conversation } from "./conversation";
import { embed } from "./post";
import { calm, state } from "./state";
import type { EmbeddedPost, FeedItem, NewPost, Post } from "./types";

export function dialog(title: string, body: Child, options: { kind?: "wide" | "comments" | "viewer" | "story"; onclose?: () => void } = {}): HTMLDialogElement {
  const close = h("button", { class: "round", "aria-label": "Close", type: "button" }, icon("close"));
  const el = h("dialog", { "aria-label": title, class: options.kind ?? null },
    h("header", null, close, h("h2", null, title), h("span")), h("div", { class: "dialog-body" }, body));
  close.addEventListener("click", () => el.close());
  // A press that both starts and ends on the backdrop closes the dialog.
  let pressed = false;
  el.addEventListener("pointerdown", (e) => (pressed = e.target === el));
  el.addEventListener("click", (e) => { if (pressed && e.target === el) el.dispatchEvent(new Event("cancel", { cancelable: true })) && el.close(); });
  // It fades out after closing. `inert` keeps clicks from landing on it meanwhile.
  el.addEventListener("close", () => { el.inert = true; setTimeout(() => el.remove(), calm.matches ? 0 : 200); options.onclose?.(); });
  dragAway(el);
  document.body.append(el);
  el.showModal();
  return el;
}

/** On a phone, a sheet can be pulled down by its top. */
function dragAway(el: HTMLDialogElement): void {
  const top = el.firstElementChild as HTMLElement;
  let from: number | null = null;
  let far = 0;
  top.addEventListener("pointerdown", (e) => {
    if (e.pointerType === "mouse" || innerWidth >= 700 || (e.target as Element).closest("button")) return;
    from = e.clientY; far = 0;
    top.setPointerCapture(e.pointerId);
    el.classList.add("pulled");
  });
  top.addEventListener("pointermove", (e) => { if (from !== null) { far = Math.max(0, e.clientY - from); el.style.transform = `translateY(${far}px)`; } });
  const drop = (e: PointerEvent) => {
    if (from === null) return;
    from = null;
    el.classList.remove("pulled");
    if (e.type === "pointerup" && far > 90 && el.dispatchEvent(new Event("cancel", { cancelable: true }))) el.close();
    el.style.transform = "";
  };
  top.addEventListener("pointerup", drop);
  top.addEventListener("pointercancel", drop);
}

export function confirm(title: string, text: string, action: string, run: () => Promise<unknown>): void {
  const error = h("p", { class: "error", role: "alert" });
  const el = dialog(title, [
    h("p", null, text), error,
    h("div", { class: "row end" },
      h("button", { class: "button quiet", onclick: () => el.close() }, "Cancel"),
      h("button", { class: "button danger", onclick: busy(async () => {
        try { await run(); el.close(); } catch (e) { error.textContent = asError(e).message; }
      }) }, action)),
  ]);
}

/** Closes the topmost menu or dialog, for Android's back button. Returns
 * false when nothing was open. */
export function closeTop(): boolean {
  const open = document.querySelector(".menu");
  if (open) { document.dispatchEvent(new Event("pointerdown")); return true; }
  const top = [...document.querySelectorAll<HTMLDialogElement>("dialog[open]")].at(-1);
  const panel = document.querySelector(".stickers:not([hidden])");
  if (!top && panel) { panel.dispatchEvent(new Event("rivet:close")); return true; }
  if (!top) return false;
  if (top.dispatchEvent(new Event("cancel", { cancelable: true }))) top.close();
  return true;
}

export interface MenuItem { label: string; run: () => void; danger?: boolean }

export function menu(anchor: HTMLElement, items: MenuItem[]): void {
  document.querySelector(".menu")?.remove();
  const el = h("div", { class: "menu", role: "menu" },
    items.map((item) => h("button", { role: "menuitem", class: item.danger ? "danger" : null, onclick: () => { close(); item.run(); } }, item.label)));
  const close = () => { el.remove(); document.removeEventListener("pointerdown", outside, true); anchor.setAttribute("aria-expanded", "false"); };
  const outside = (e: Event) => { if (!el.contains(e.target as Node)) close(); };
  el.addEventListener("keydown", (e) => {
    const all = [...el.children] as HTMLElement[];
    const at = all.indexOf(document.activeElement as HTMLElement);
    if (e.key === "Escape" || e.key === "Tab") { close(); anchor.focus(); e.preventDefault(); e.stopPropagation(); }
    if (e.key === "ArrowDown") { all[(at + 1) % all.length]!.focus(); e.preventDefault(); }
    if (e.key === "ArrowUp") { all[(at - 1 + all.length) % all.length]!.focus(); e.preventDefault(); }
  });
  (anchor.closest("dialog") ?? document.body).append(el);
  const a = anchor.getBoundingClientRect(), m = el.getBoundingClientRect();
  // Opens towards the middle of the window.
  const left = a.left > innerWidth / 2 ? a.right - m.width : a.left;
  el.style.left = `${Math.max(8, Math.min(left, innerWidth - m.width - 8))}px`;
  el.style.top = `${a.bottom + m.height + 8 > innerHeight ? Math.max(8, a.top - m.height - 4) : a.bottom + 4}px`;
  document.addEventListener("pointerdown", outside, true);
  anchor.setAttribute("aria-expanded", "true");
  (el.firstElementChild as HTMLElement).focus();
}

const MAX = 300;
export const length = (text: string) => [...text.trim()].length;

export function field(label: string, input: HTMLElement, hint?: Child): HTMLElement {
  return h("label", { class: "field" }, h("span", null, label), input, hint ? h("small", null, hint) : null);
}

/** A password box with a button that shows what was typed. */
export function passwordField(label: string, input: HTMLInputElement, hint?: Child): HTMLElement {
  const show = h("button", { type: "button", class: "link", "aria-label": "Show password", onclick: () => {
    const hidden = input.type === "password";
    input.type = hidden ? "text" : "password";
    show.textContent = hidden ? "Hide" : "Show";
    show.setAttribute("aria-label", hidden ? "Hide password" : "Show password");
    input.focus();
  } }, "Show");
  return field(label, h("div", { class: "secret" }, input, show), hint);
}

/** The composer, for posts, replies, quotes and clips. */
export function compose(options: { reply?: EmbeddedPost; quote?: EmbeddedPost; clip?: boolean } = {}): void {
  const { reply, quote } = options;
  let clip = false; // a link to a video somewhere else
  let photos: Picture[] = [];
  let video: Video | null = null;
  let working: AbortController | null = null; // while a video is being converted
  let sending: number[] | null = null;
  const text = h("textarea", {
    rows: 5, "aria-label": "Post text", autofocus: true,
    placeholder: reply ? `Reply to @${reply.author.handle}` : quote ? "Add your thoughts" : "What's on your mind?",
  });
  const count = h("span", { class: "count", role: "status" });
  const dial = svg("circle", { class: "fill", cx: 13, cy: 13, r: 10, pathLength: 100, "stroke-dasharray": "0 100" });
  const meter = svg("svg", { class: "dial", viewBox: "0 0 26 26", "aria-hidden": "true" }, svg("circle", { cx: 13, cy: 13, r: 10 }), dial);
  const error = h("p", { class: "error", role: "alert" });
  const url = h("input", { type: "url", inputmode: "url", placeholder: "https://example.org/video.mp4", autocomplete: "off" });
  const poster = h("input", { type: "url", inputmode: "url", placeholder: "https://example.org/cover.jpg", autocomplete: "off" });
  const credit = h("input", { type: "text", maxlength: 120, placeholder: "Who made it, and under which licence", autocomplete: "off" });
  const clipFields = h("div", { class: "clip-fields" },
    field("Video link", url, "A direct link to an MP4 or WebM file. Pages from TikTok or YouTube won't work."),
    field("Cover image link (optional)", poster), field("Credit (optional)", credit),
    h("p", { class: "hint" }, "Whoever hosts the file can see the IP address of people who watch it. Only share videos you're allowed to."),
    h("div", { class: "row end" }, h("button", { class: "link", type: "button", onclick: () => { clip = false; url.value = ""; update(); } }, "Remove link")));
  // Where a video shows up.
  const place = (value: string, title: string, text: string, checked = false) =>
    h("label", null, h("input", { type: "radio", name: "place", value, checked }), h("b", null, title), h("small", null, text));
  const inClips = place("clips", "Clips", "In Clips and on your profile's Clips tab, not in Home.", !!options.clip);
  const places = h("div", { class: "places", role: "radiogroup", "aria-label": "Where to show the video", hidden: true },
    place("feed", "Post", "In Home and on your profile, not in Clips.", !options.clip), inClips);
  const send = h("button", { class: "button", type: "submit" }, reply ? "Reply" : "Post");
  const added = h("div", { class: "added", hidden: true });
  const bar = h("progress", { max: 1, value: 0 });
  const doing = h("div", { class: "doing", role: "status", hidden: true }, h("span"), bar);
  const work = (text: string, part = 0) => { doing.hidden = !text; doing.firstElementChild!.textContent = text; bar.value = part; };
  const tool = (name: "photo" | "clips" | "link", label: string, run: () => void) =>
    h("button", { class: "round", type: "button", "aria-label": label, title: label, onclick: run }, icon(name));
  const tools = [
    tool("photo", "Add photos", () => choose("image/*", true, (files) => void addPhotos(files))),
    ...(reply || quote ? [] : [tool("clips", "Add a video", () => choose("video/*", false, ([file]) => void addVideo(file!))),
      tool("link", "Add a link to a video", () => { clip = true; update(); url.focus(); })])];

  // Pictures of what's added, each with a button to take it away.
  const previews: string[] = [];
  const show = () => {
    previews.splice(0).forEach((u) => URL.revokeObjectURL(u));
    const look = (blob: Blob) => { const u = URL.createObjectURL(blob); previews.push(u); return u; };
    const away = (label: string, run: () => void) => h("button", { class: "round", type: "button", "aria-label": label, onclick: () => { run(); show(); update(); } }, icon("close"));
    added.replaceChildren(...photos.map((p, i) => h("div", null, h("img", { src: look(p.blob), alt: `Photo ${i + 1}` }), away(`Remove photo ${i + 1}`, () => { photos = photos.filter((x) => x !== p); }))),
      ...(video ? [h("div", { class: "film" }, h("video", { src: look(video.blob), poster: video.cover ? look(video.cover.blob) : null, controls: true, muted: true, loop: true, playsInline: true }), away("Remove the video", () => { video = null; }))] : []));
    added.hidden = !added.childElementCount;
    added.dataset.count = String(photos.length);
  };

  async function addPhotos(files: File[]): Promise<void> {
    error.textContent = "";
    const room = 4 - photos.length;
    if (files.length > room) error.textContent = "You can add up to 4 photos.";
    work("Getting your photos ready…");
    for (const file of files.slice(0, room)) {
      try { photos.push(await preparePhoto(file)); } catch (e) { error.textContent = asError(e).message; }
    }
    work("");
    show();
    update();
  }

  async function addVideo(file: File): Promise<void> {
    error.textContent = "";
    const mine = working = new AbortController();
    work("Getting your video ready…");
    update();
    try {
      const ready = await prepareVideo(file, (part) => work("Getting your video ready…", part), mine.signal);
      if (!mine.signal.aborted) video = ready;
    } catch (e) { if (!mine.signal.aborted) error.textContent = asError(e).message; }
    if (working === mine) working = null;
    work("");
    show();
    update();
  }

  const update = () => {
    const n = length(text.value);
    count.textContent = n > MAX - 60 ? String(MAX - n) : "";
    count.classList.toggle("over", n > MAX);
    meter.classList.toggle("over", n > MAX);
    dial.setAttribute("stroke-dasharray", `${Math.min(100, (n / MAX) * 100)} 100`);
    dial.setAttribute("visibility", n ? "visible" : "hidden");
    send.disabled = !!working || !!sending || n > MAX || (n === 0 && !photos.length && !video && !(clip && url.value.trim()));
    clipFields.hidden = !clip;
    places.hidden = !clip && !video;
    // Photos, a video and a link don't go together.
    tools.forEach((t, i) => { t.disabled = !!working || !!sending || clip || !!video || (i ? photos.length > 0 : photos.length >= 4); });
  };
  const form = h("form", {
    onsubmit: async (e: Event) => {
      e.preventDefault();
      if (send.disabled) return;
      send.disabled = true;
      error.textContent = "";
      try {
        const post: NewPost = { body: text.value };
        if (reply) post.reply_to = reply.id;
        if (quote) post.quote_of = quote.id;
        if (clip && url.value.trim()) {
          send.textContent = "Checking video…";
          post.media_url = await checkClip(url.value);
          if (poster.value.trim()) post.poster_url = poster.value;
          if (credit.value.trim()) post.credit = credit.value;
        }
        if ((post.media_url || video) && !inClips.querySelector("input")!.checked) post.feed_only = true;
        let item: FeedItem;
        if (photos.length || video) {
          sending = [];
          update();
          work("Uploading…");
          const take = async (blob: Blob) => { const id = await hand(blob); sending!.push(id); return id; };
          const pictures = [];
          for (const { blob, width, height } of photos) pictures.push({ id: await take(blob), width, height });
          const film = video && { id: await take(video.blob), cover: video.cover ? await take(video.cover.blob) : null };
          item = await share(post, pictures, film, (part) => work(part < 1 ? "Uploading…" : "Almost there…", part));
        } else item = await write<FeedItem>({ kind: "post", post });
        sent = true;
        el.close();
        document.dispatchEvent(new CustomEvent("rivet:posted", { detail: item }));
        toast(reply ? "Reply posted." : item.post?.media?.in_clips ? "Posted in Clips." : "Posted.");
      } catch (e) {
        error.textContent = asError(e).message;
      } finally {
        if (sending?.length) void fileDrop(sending);
        sending = null;
        work("");
        send.textContent = reply ? "Reply" : "Post";
        update();
      }
    },
  }, h("div", { class: "write" }, avatar(state.me!), text), added, reply || quote ? null : [clipFields, places], doing, error,
    h("div", { class: "row toolbar" }, tools, h("span", { class: "grow" }), count, meter, send));
  form.addEventListener("input", update);
  text.addEventListener("paste", (e) => {
    const files = [...(e.clipboardData?.files ?? [])].filter((f) => f.type.startsWith("image/"));
    if (!files.length || tools[0]!.disabled) return;
    e.preventDefault();
    void addPhotos(files);
  });
  form.addEventListener("keydown", (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) form.requestSubmit(); });
  update();

  let sent = false;
  const el = dialog(reply ? "Reply" : quote ? "Quote" : "New post", [reply || quote ? embed(reply ?? quote!) : null, form], { kind: "wide", onclose: () => {
    working?.abort();
    if (sending?.length) void fileDrop(sending); // stops an upload that's still going
    previews.forEach((u) => URL.revokeObjectURL(u));
  } });
  // Don't lose a draft to a stray Escape or click.
  el.addEventListener("cancel", (e) => {
    if (sent || !(text.value.trim() || url.value.trim() || photos.length || video || working)) return;
    e.preventDefault();
    confirm("Discard this draft?", "What you've written won't be saved.", "Discard", async () => { sent = true; el.close(); });
  });
  text.focus();
  if (options.clip) tools[1]!.click();
}

/** The replies to a clip, next to it or over it, while it keeps playing. */
export function comments(post: Post): void {
  const list = conversation(post.id, () => h("p", { class: "hint pad" }, "No comments yet. Start the conversation."));
  const text = h("textarea", { rows: 1, placeholder: "Add a comment", "aria-label": `Reply to @${post.author.handle}` });
  const error = h("p", { class: "error", role: "alert" });
  const send = h("button", { class: "button", type: "submit", "aria-label": "Send", disabled: true }, icon("send"));
  const update = () => { const n = length(text.value); send.disabled = !n || n > MAX; error.textContent = n > MAX ? `${n - MAX} characters too long.` : ""; };
  const form = h("form", { class: "quick", onsubmit: async (e: Event) => {
    e.preventDefault();
    if (send.disabled) return;
    send.disabled = true;
    try {
      const item = await write<FeedItem>({ kind: "post", post: { body: text.value, reply_to: post.id } });
      text.value = "";
      document.dispatchEvent(new CustomEvent("rivet:posted", { detail: item }));
    } catch (err) { error.textContent = asError(err).message; send.disabled = false; return; }
    update();
  } }, avatar(state.me!), text, send, error);
  form.addEventListener("input", update);
  form.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); form.requestSubmit(); } });
  dialog("Comments", [list, form], { kind: "comments" });
}

const REASONS: [string, string][] = [
  ["spam", "Spam or scam"], ["harassment", "Harassment or bullying"], ["hate", "Hate"], ["violence", "Violence or threats"],
  ["sexual", "Sexual content"], ["illegal", "Illegal content"], ["copyright", "Uses someone's work without permission"], ["other", "Something else"],
];

export function report(target: { post_id?: number; handle?: string }): void {
  const reason = h("select", null, REASONS.map(([value, label]) => h("option", { value }, label)));
  const detail = h("textarea", { rows: 3, maxlength: 300 });
  const error = h("p", { class: "error", role: "alert" });
  const el = dialog(target.post_id ? "Report post" : `Report @${target.handle}`, h("form", {
    onsubmit: async (e: Event) => {
      e.preventDefault();
      try {
        await write({ kind: "report", report: { ...target, reason: reason.value, detail: detail.value } });
        el.close();
        toast("Report sent. A moderator will look at it.");
      } catch (e) { error.textContent = asError(e).message; }
    },
  }, field("What's wrong?", reason), field("Anything else we should know? (optional)", detail), error,
    h("div", { class: "row end" }, h("button", { class: "button", type: "submit" }, "Send report"))));
}

export const PASSWORD_HINT = "At least 8 characters. Nobody can reset it for you, so keep it somewhere safe.";

export function changePassword(done?: () => void): void {
  const first = state.me!.has_password === false;
  const input = h("input", { type: "password", autocomplete: "new-password", autocapitalize: "none", spellcheck: "false", required: true });
  const error = h("p", { class: "error", role: "alert" });
  const save = h("button", { class: "button", type: "submit" }, "Save password");
  const el = dialog(first ? "Set a password" : "Change password", h("form", {
    onsubmit: async (e: Event) => {
      e.preventDefault();
      if (save.disabled) return;
      save.disabled = true;
      error.textContent = "";
      try {
        state.me!.has_password = (await setPassword(input.value)).data.has_password;
        el.close();
        toast("Password saved.");
        done?.();
      } catch (e) { error.textContent = asError(e).message; }
      save.disabled = false;
    },
  }, h("p", null, first
      ? `Log in on any device with your username, ${state.me!.handle}, and this password.`
      : "Use the new password the next time you log in. Devices that are already logged in stay logged in."),
    passwordField("New password", input, PASSWORD_HINT), error,
    h("div", { class: "row end" }, save)));
}

/** The username is all over the app, so it starts again with the new one. */
export function restartAs(handle: string): void {
  sessionStorage.setItem("notice", `You're @${handle} now. Log in with that name from now on.`);
  location.hash = "#/home";
  location.reload();
}

/** Asks whether to take the username a moderator suggested. */
export function askRename(): void {
  const me = state.me, to = me?.rename_to;
  document.querySelector<HTMLDialogElement>("dialog.rename")?.close();
  if (!me || !to || me.suspended) return;
  const input = h("input", { type: "password", autocomplete: "current-password", autocapitalize: "none", spellcheck: "false", required: true });
  const error = h("p", { class: "error", role: "alert" });
  const accept = h("button", { class: "button", type: "submit" }, `Change to @${to}`);
  const el = dialog("A new username?", h("form", {
    onsubmit: async (e: Event) => {
      e.preventDefault();
      if (accept.disabled) return;
      accept.disabled = true;
      error.textContent = "";
      try {
        await acceptUsername(to, input.value);
        restartAs(to);
      } catch (e) { error.textContent = asError(e).message; accept.disabled = false; }
    },
  }, h("p", null, "A moderator suggests changing your username from ", h("b", null, `@${me.handle}`), " to ", h("b", null, `@${to}`), ". It only changes if you agree."),
    h("p", { class: "hint" }, "Your posts, chats and followers stay, and so does your password. Nobody else can take your old username."),
    me.has_password === false ? null : passwordField("Your password", input), error,
    h("div", { class: "row end wrap" }, h("button", { class: "button quiet", type: "button", onclick: busy(async () => {
      try { await write({ kind: "decline_username" }); me.rename_to = null; el.close(); toast("Your username stays the same."); }
      catch (e) { error.textContent = asError(e).message; }
    }) }, `Keep @${me.handle}`), accept)));
  el.classList.add("rename");
}

export function backup(onclose?: () => void): void {
  const one = h("input", { type: "password", autocomplete: "new-password", minlength: 10, required: true });
  const two = h("input", { type: "password", autocomplete: "new-password", required: true });
  const error = h("p", { class: "error", role: "alert" });
  const save = h("button", { class: "button", type: "submit" }, "Save backup file");
  const el = dialog("Save a backup file", h("form", {
    onsubmit: async (e: Event) => {
      e.preventDefault();
      if ([...one.value].length < 10) { error.textContent = "Use at least 10 characters."; return; }
      if (one.value !== two.value) { error.textContent = "The passphrases don't match."; return; }
      save.disabled = true;
      error.textContent = "";
      try {
        if (await exportKey(state.me!.handle, one.value)) {
          localStorage.setItem("backed-up", state.me!.handle);
          el.close();
          toast("Backup saved. Keep the file and the passphrase somewhere safe.");
        }
      } catch (e) { error.textContent = asError(e).message; }
      save.disabled = false;
    },
  }, h("p", null, "This file lets you back in if you forget your password. It's locked with its own passphrase, which nobody can reset for you either."),
    field("Passphrase", one, "At least 10 characters. A few random words work well."), field("Repeat passphrase", two), error,
    h("div", { class: "row end" }, save)), { onclose });
}
