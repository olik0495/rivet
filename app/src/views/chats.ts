import { asError, read, saved, sendMessage, typing, write } from "../api";
import { menu, report, type MenuItem } from "../dialogs";
import { h, icon, toast } from "../dom";
import { avatar, clock, day, fullTime, number, rich, time } from "../format";
import { clearUnread, file, inbox, isOnline, refreshInbox, talk, watching } from "../live";
import { arrive, empty, failure, skeleton, staleNote } from "../list";
import { swipeToReply } from "../gestures";
import { block } from "../post";
import { openStories } from "../stories";
import { state as app } from "../state";
import { fromPicture, isMine, keep, openSticker, sticker, stickerPanel } from "../stickers";
import { back, go, type View } from "../router";
import type { Chat, ChatMessage, Conversation, LiveEvent, Page, Quoted, Stories, User } from "../types";

/** Listens while a screen is showing, and stops when it isn't. */
function listening(on: Record<string, (detail: never) => void>, showing?: () => void, gone?: () => void): Pick<View, "enter" | "leave"> {
  const entries = Object.entries(on).map(([name, run]) => [`rivet:${name}`, (e: Event) => run((e as CustomEvent).detail as never)] as const);
  const enter = () => { entries.forEach(([name, run]) => document.addEventListener(name, run)); showing?.(); };
  enter();
  return { enter, leave: () => { entries.forEach(([name, run]) => document.removeEventListener(name, run)); gone?.(); } };
}

const preview = (chat: Chat) => !chat.last ? "Message deleted" : chat.last.text === null && !chat.last.sticker ? "Can't be shown" : `${chat.last.mine ? "You: " : ""}${chat.last.text ?? "Sticker"}`;

/** The flame next to a friend. It's grey until you've both written today. */
function flame(chat: Chat | undefined): HTMLElement | null {
  const { days = 0, today = false } = chat?.streak ?? {};
  if (!days || !chat!.can_chat) return null;
  const about = `${days} ${days === 1 ? "day" : "days"} in a row${today ? "" : ". Both write today to keep it."}`;
  return h("span", { class: `streak${today ? " lit" : ""}`, title: about, role: "img", "aria-label": `Streak: ${about}` }, icon("flame"), number(days));
}

function chatRow(chat: Chat): HTMLElement {
  return h("div", { class: `user chat-row${chat.unread ? " unread" : ""}`, "data-author": chat.user.handle }, avatar(chat.user),
    h("div", null, h("div", { class: "row named" }, h("a", { class: "name stretched", href: `#/chat/${chat.user.handle}` }, chat.user.display_name), flame(chat)), h("span", { class: "handle" }, preview(chat))),
    h("div", { class: "side-note" }, chat.last ? time(chat.last.created_at) : null,
      chat.unread ? h("b", { class: "badge", "aria-label": `${chat.unread} unread` }, number(chat.unread)) : null));
}

/** Everyone you can chat with, as a row of faces: online people first. */
function friends(): HTMLElement {
  const row = h("div", { class: "tray", role: "group", "aria-label": "People you can chat with", hidden: true });
  let people: User[] = [];
  const draw = () => {
    row.hidden = !people.length;
    row.replaceChildren(...[...people].sort((a, b) => Number(isOnline(b.handle)) - Number(isOnline(a.handle))).map((user) =>
      h("a", { href: `#/chat/${user.handle}`, "aria-label": `Chat with ${user.display_name}${isOnline(user.handle) ? ", online" : ""}` }, h("div", { class: "ring" }, avatar(user)), h("span", null, user.handle))));
  };
  read<Page<User>>({ kind: "friends" }).then(({ data }) => { people = data.items; draw(); }, () => {});
  return Object.assign(row, { draw });
}

export function chats(): View {
  const faces = friends() as HTMLElement & { draw(): void };
  const list = h("div", { class: "items" }, skeleton(3));
  const draw = () => {
    const known = new Set([...list.querySelectorAll<HTMLElement>(".chat-row")].map((el) => el.dataset.author));
    const rows = inbox.map(chatRow);
    rows.forEach((row, i) => { if (!known.has(row.dataset.author)) arrive(row, i); });
    list.replaceChildren(...(rows.length ? rows
      : [empty("No chats yet", "You can chat with people you follow who follow you back.", h("a", { class: "button", href: "#/explore/recent" }, "Find people"))]));
  };
  const node = h("div", { class: "page" }, h("header", { class: "bar" }, h("h1", null, "Chats")), faces, list);
  return { title: "Chats", node, ...listening({ inbox: draw, presence: () => faces.draw() }, () => { talk.list = true; void refreshInbox(); }, () => { talk.list = false; }) };
}

/** Messages less than five minutes apart belong together. */
const near = (a: ChatMessage | undefined, b: ChatMessage | undefined) => !!a && !!b && a.mine === b.mine && Math.abs(a.created_at - b.created_at) < 300;

export function chat(handle: string): View {
  const messages: ChatMessage[] = []; // oldest first
  const drawn = new Map<number, HTMLElement>();
  let user: User = inbox.find((c) => c.user.handle === handle)?.user ?? { handle, display_name: handle };
  let next: number | null = null;
  let loading = false;
  let showing = true;
  let pending = 0; // ids of messages on their way are negative
  let [delivered, seenByThem] = [0, 0]; // the newest messages that reached them, and that they read

  const status = h("small", { role: "status" });
  const who = h("a", { class: "who", href: `#/u/${handle}` });
  const more = h("button", { class: "round", "aria-label": "More", onclick: () => menu(more, [
    { label: "View profile", run: () => go(`/u/${handle}`) },
    { label: "Report", run: () => report({ handle }) },
    { label: `Block @${handle}`, danger: true, run: () => block(handle, () => go("/chats", true)) },
  ]) }, icon("more"));
  const lines = h("div", { class: "lines", role: "log", "aria-label": "Messages", tabindex: 0 });
  const dots = h("div", { class: "msg typing", hidden: true }, h("div", { class: "bubble", "aria-label": "Typing" }, h("i"), h("i"), h("i")));
  const top = h("div", { class: "older" });
  const box = h("div", { class: "talk-scroll" }, top, lines, dots);
  const text = h("textarea", { rows: 1, placeholder: "Message", "aria-label": `Message to @${handle}`, maxlength: 4000 });
  const error = h("p", { class: "error", role: "alert" });
  const send = h("button", { class: "button", type: "submit", "aria-label": "Send", disabled: true }, icon("send"));
  const panel = stickerPanel((reference) => { void put({ text: null, sticker: reference }); });
  const pick = h("button", { class: "round", type: "button", "aria-label": "Stickers", "aria-expanded": "false", onclick: () => openPanel(!!panel.hidden) }, icon("sticker"));
  const openPanel = (on: boolean) => {
    const low = atEnd();
    panel.toggle(on);
    pick.setAttribute("aria-expanded", String(on));
    if (on) text.blur();
    if (low) requestAnimationFrame(() => toEnd(false));
  };
  panel.addEventListener("rivet:close", () => openPanel(false));
  panel.addEventListener("keydown", (e) => { if (e.key === "Escape") { openPanel(false); pick.focus(); } });
  // The message you're answering, above the box you type in.
  let answering: ChatMessage | null = null;
  const answer = h("div", { class: "answering", hidden: true });
  const reply = (to: ChatMessage | null) => {
    answering = to;
    answer.hidden = !to;
    if (!to) return;
    answer.replaceChildren(quote(to), h("button", { class: "round", type: "button", "aria-label": "Don't reply to this message", onclick: () => reply(null) }, icon("close")));
    text.focus();
  };
  const form = h("form", { class: "quick talk-box", onsubmit: (e: Event) => { e.preventDefault(); void submit(); } }, answer, pick, text, send, error);
  const closed = h("p", { class: "talk-closed", hidden: true }, "You can chat again when you follow each other.");
  const node = h("div", { class: "page talk" },
    h("header", { class: "bar" }, h("button", { class: "round", "aria-label": "Back", onclick: back }, icon("back")), who, more), box, form, panel, closed);

  const drawWho = () => who.replaceChildren(avatar(user), h("div", null, h("div", { class: "row named" }, h("h1", null, user.display_name), flame(inbox.find((c) => c.user.handle === handle))), status));
  let typingUntil: ReturnType<typeof setTimeout> | undefined;
  const drawStatus = () => {
    status.textContent = !dots.hidden ? "Typing…" : isOnline(handle) ? "Online" : "Offline";
    status.className = isOnline(handle) || !dots.hidden ? "on" : "";
  };
  const showTyping = (on: boolean) => {
    clearTimeout(typingUntil);
    if (on) typingUntil = setTimeout(() => showTyping(false), 4500);
    if (dots.hidden === !on) return;
    const low = atEnd();
    dots.hidden = !on;
    drawStatus();
    if (low) toEnd();
  };

  const atEnd = () => box.scrollHeight - box.scrollTop - box.clientHeight < 120;
  const toEnd = (smooth = true) => box.scrollTo({ top: box.scrollHeight, behavior: smooth ? "smooth" : "instant" });

  /** A small copy of the message that's being answered. */
  function quote(to: Quoted): HTMLElement {
    return h("div", { class: "quote" }, h("b", null, to.gone ? "" : to.mine ? "You" : user.display_name),
      h("span", null, to.gone ? "Message deleted" : to.sticker ? "Sticker" : to.text ?? "Can't be shown"),
      to.sticker && !to.gone ? sticker(to.sticker) : null);
  }

  /** Opens the story a message is about, if it's still there. */
  async function showStory(id: number, mine: boolean, from: HTMLElement): Promise<void> {
    const found = await read<Page<Stories>>({ kind: "stories_of", handle: mine ? handle : app.me!.handle }).then(({ data }) => data.items[0], () => undefined);
    const story = found?.items.find((s) => s.id === id);
    if (story) openStories([{ ...found!, items: [story] }], 0, from); else toast("That story is gone.");
  }

  /** Goes to the message that was answered, if it's still loaded. */
  function show(id: number): void {
    const el = drawn.get(id);
    if (!el) { toast("That message is further up."); return; }
    el.scrollIntoView({ block: "center", behavior: "smooth" });
    el.classList.remove("found");
    requestAnimationFrame(() => el.classList.add("found"));
    setTimeout(() => el.classList.remove("found"), 1600);
  }

  function options(anchor: HTMLElement, message: ChatMessage): void {
    const items: MenuItem[] = [];
    if (message.id > 0 && !form.hidden) items.push({ label: "Reply", run: () => reply(message) });
    if (message.text) items.push({ label: "Copy text", run: () => void navigator.clipboard.writeText(message.text!).then(() => toast("Copied."), () => toast("Copying isn't available.")) });
    if (drawn.get(message.id)?.classList.contains("failed")) items.push({ label: "Try again", run: () => { error.textContent = ""; void deliver(message); } });
    if (message.sticker && message.id > 0 && !isMine(message.sticker)) items.push({ label: "Save sticker", run: () => void keep(message.sticker!) });
    if (message.mine && message.id > 0)
      items.push({ label: "Unsend", danger: true, run: async () => {
        try { await write({ kind: "unsend", id: message.id }); remove(message.id); void refreshInbox(); } catch (e) { toast(asError(e).message); }
      } });
    if (items.length) menu(anchor, items);
  }

  function line(message: ChatMessage): HTMLElement {
    const button = h("button", { class: "round", "aria-label": "Message options", onclick: () => options(button, message) }, icon("more"));
    const back = h("button", { class: "round", "aria-label": "Reply", title: "Reply", onclick: () => { if (message.id > 0 && !form.hidden) reply(message); } }, icon("reply"));
    const above = message.reply ? h("button", { class: "quoted", type: "button", "aria-label": "Go to the message this answers", onclick: (e: Event) => { e.stopPropagation(); show(message.reply!.id); } }, quote(message.reply)) : null;
    const about = message.story ? h("button", { class: "about-story", type: "button", onclick: (e: Event) => void showStory(message.story!, message.mine, e.currentTarget as HTMLElement) }, message.mine ? `You answered ${user.display_name}'s story` : "Answered your story") : null;
    if (message.sticker) {
      const open = h("button", { class: "bubble sent-sticker", title: fullTime(message.created_at), "aria-label": "Open sticker", onclick: () => openSticker(message.sticker!) }, sticker(message.sticker));
      return h("div", { class: `msg${message.mine ? " mine" : ""}`, "data-message": message.id }, above ? h("div", { class: "answer" }, above, open) : open, button, back);
    }
    const bubble = h("div", { class: "bubble", title: fullTime(message.created_at) }, above, message.text === null ? h("em", null, "This message can't be shown.") : rich(message.text));
    // Three emoji or fewer stand on their own.
    if (message.text && !above && /^(?:\p{Extended_Pictographic}(?:\uFE0F|\u200D\p{Extended_Pictographic}|\p{Emoji_Modifier})*\s*){1,3}$/u.test(message.text)) bubble.classList.add("big");
    const el = h("div", { class: `msg${message.mine ? " mine" : ""}`, "data-message": message.id }, about ? h("div", { class: "answer" }, about, bubble) : bubble, button, back);
    bubble.addEventListener("click", (e) => { if (!(e.target as Element).closest("a")) el.classList.toggle("picked"); });
    return el;
  }

  /** Puts day and time marks, and the corners of grouped bubbles, right. */
  function arrange(): void {
    const newest = [...messages].reverse().find((m) => m.mine && m.id > 0);
    const state = (m: ChatMessage) => m !== newest ? "" : ` · ${m.id <= seenByThem ? "Read" : m.id <= delivered ? "Delivered" : "Sent"}`;
    lines.querySelectorAll(".day, .stamp").forEach((el) => el.remove());
    messages.forEach((m, i) => {
      const el = drawn.get(m.id)!;
      const [before, after] = [messages[i - 1], messages[i + 1]];
      if (!before || day(before.created_at) !== day(m.created_at)) el.before(h("div", { class: "day" }, day(m.created_at)));
      el.classList.toggle("joined", near(before, m));
      el.classList.toggle("joins", near(m, after));
      if (!near(m, after)) el.after(h("div", { class: `stamp${m.mine ? " mine" : ""}` }, el.classList.contains("sending") ? "Sending…" : el.classList.contains("failed") ? "Not sent" : `${clock(m.created_at)}${state(m)}`));
    });
    lines.querySelector(".state")?.remove();
    if (!messages.length && !loading) lines.append(empty(`Say hi to ${user.display_name}`, "Only the two of you can read this chat."));
  }

  function add(message: ChatMessage, animate = true): void {
    if (drawn.has(message.id)) return;
    const low = atEnd() || message.mine;
    const el = line(message);
    if (animate) { el.classList.add("arrives"); el.addEventListener("animationend", () => el.classList.remove("arrives"), { once: true }); }
    messages.push(message);
    drawn.set(message.id, el);
    lines.append(el);
    arrange();
    if (low && showing) toEnd();
  }

  function remove(id: number): void {
    const at = messages.findIndex((m) => m.id === id);
    if (at < 0) return;
    messages.splice(at, 1);
    drawn.get(id)!.remove();
    drawn.delete(id);
    if (answering?.id === id) reply(null);
    // What was taken back disappears from the answers to it, too.
    for (const m of messages) if (m.reply?.id === id && !m.reply.gone) {
      m.reply = { id, mine: m.reply.mine, text: null, gone: true };
      drawn.get(m.id)?.querySelector(".quoted")?.replaceChildren(quote(m.reply));
    }
    arrange();
  }

  /** The other person's app has everything up to one message, and they read up to another. */
  function reached(there: number, read: number): void {
    if (there <= delivered && read <= seenByThem) return;
    [delivered, seenByThem] = [Math.max(delivered, there, read), Math.max(seenByThem, read)];
    arrange();
  }

  /** The server has it: the bubble gets its real id. */
  function settle(id: number, sent: ChatMessage): void {
    const el = drawn.get(id);
    const at = messages.findIndex((m) => m.id === id);
    if (!el || at < 0) return;
    if (drawn.has(sent.id)) { remove(id); return; }
    el.classList.remove("sending", "failed");
    el.dataset.message = String(sent.id);
    Object.assign(messages[at]!, sent);
    drawn.delete(id);
    drawn.set(sent.id, el);
    arrange();
  }

  async function deliver(message: ChatMessage): Promise<void> {
    const id = message.id;
    const el = drawn.get(id)!;
    el.classList.remove("failed");
    el.classList.add("sending");
    arrange();
    try {
      const sent = await sendMessage(handle, message);
      settle(id, sent);
      file(user, sent);
    } catch (e) {
      if (!drawn.has(id)) return; // it arrived after all
      el.classList.remove("sending");
      el.classList.add("failed");
      arrange();
      error.replaceChildren(`${asError(e).message} `, h("button", { class: "link", type: "button", onclick: () => { error.textContent = ""; void deliver(message); } }, "Try again"));
      if (asError(e).code === "not_friends") allow(false);
    }
  }

  async function submit(): Promise<void> {
    const body = text.value.trim();
    if (!body || send.disabled) return;
    text.value = "";
    update();
    text.focus();
    await put({ text: body });
  }

  async function put(content: Pick<ChatMessage, "text" | "sticker">): Promise<void> {
    const message: ChatMessage = { id: --pending, mine: true, created_at: Date.now() / 1000, reply: answering, ...content };
    reply(null);
    add(message);
    await deliver(message);
  }

  let told = 0;
  const update = () => {
    const n = [...text.value.trim()].length;
    send.disabled = !n || n > 1000;
    error.textContent = n > 1000 ? `${n - 1000} characters too long.` : "";
  };
  text.addEventListener("input", () => {
    update();
    if (text.value && Date.now() - told > 2500) { told = Date.now(); typing(handle).catch(() => {}); }
  });
  text.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing && matchMedia("(hover: hover)").matches) { e.preventDefault(); form.requestSubmit(); }
  });

  // Stickers from the phone's keyboard arrive this way too. See main.ts.
  node.addEventListener("paste", (e) => {
    const file = [...(e.clipboardData?.files ?? [])].find((f) => f.type.startsWith("image/"));
    if (!file || form.hidden || e.clipboardData!.getData("text/plain")) return;
    e.preventDefault();
    void fromPicture(file, (reference) => void put({ text: null, sticker: reference }));
  });

  swipeToReply(lines, (id) => { const message = messages.find((m) => m.id === id); if (message && !form.hidden) reply(message); });

  text.addEventListener("focus", () => { if (matchMedia("(hover: none)").matches) openPanel(false); });

  const allow = (on: boolean) => { form.hidden = !on; if (!on) openPanel(false); closed.hidden = on; };

  let seeing: ReturnType<typeof setTimeout> | undefined;
  /** Marks the chat as read once its newest message has been on screen. */
  function seen(): void {
    clearTimeout(seeing);
    seeing = setTimeout(() => {
      const newest = [...messages].reverse().find((m) => m.id > 0);
      if (!showing || !watching() || !newest || !inbox.find((c) => c.user.handle === handle)?.unread) return;
      clearUnread(handle);
      write({ kind: "seen_chat", handle, last: newest.id }).catch(() => {});
    }, 500);
  }

  const watch = new IntersectionObserver((entries) => { if (entries.some((e) => e.isIntersecting) && next !== null && !loading) void older(); }, { root: box, rootMargin: "400px" });

  async function older(): Promise<void> {
    loading = true;
    try {
      const { data } = await read<Conversation>({ kind: "chat", handle, cursor: next });
      const height = box.scrollHeight - box.scrollTop;
      const fresh = data.items.filter((m) => !drawn.has(m.id)).reverse();
      const nodes = fresh.map((m) => { const el = line(m); drawn.set(m.id, el); return el; });
      messages.unshift(...fresh);
      lines.prepend(...nodes);
      next = data.next;
      arrange();
      box.scrollTo({ top: box.scrollHeight - height, behavior: "instant" });
      watch.unobserve(top);
      if (next !== null) watch.observe(top);
      top.replaceChildren();
    } catch (e) {
      watch.unobserve(top);
      top.replaceChildren(h("p", { class: "hint" }, `${asError(e).message} `, h("button", { class: "link", onclick: () => { top.replaceChildren(); void older(); } }, "Try again")));
    } finally { loading = false; }
  }

  async function load(quiet = false): Promise<void> {
    if (loading) return;
    loading = true;
    const before = messages.filter((m) => m.id > 0).map((m) => m.id);
    let early = false; // the saved copy is on screen
    if (!quiet) {
      const wait = setTimeout(() => { if (loading && !early) lines.replaceChildren(skeleton(3)); }, 90);
      saved<Conversation>({ kind: "chat", handle }).then((old) => {
        if (!old?.items.length || !loading || messages.length) return;
        early = true;
        clearTimeout(wait);
        user = old.user;
        drawWho(); allow(old.can_chat);
        reached(old.delivered ?? 0, old.read ?? 0);
        const nodes = [...old.items].reverse().map((m) => { const el = line(m); drawn.set(m.id, el); messages.push(m); return el; });
        lines.replaceChildren(...nodes);
        arrange();
        toEnd(false);
      }, () => {});
    }
    try {
      const loaded = await read<Conversation>({ kind: "chat", handle });
      loading = false;
      // With the saved copy there, only what's new has to be added.
      if (early && !loaded.stale) { quiet = true; before.push(...messages.filter((m) => m.id > 0).map((m) => m.id)); next = loaded.data.next; watch.unobserve(top); if (next !== null) watch.observe(top); }
      user = loaded.data.user;
      drawWho(); drawStatus(); allow(loaded.data.can_chat);
      reached(loaded.data.delivered ?? 0, loaded.data.read ?? 0);
      if (quiet) {
        // Only what was missed while the connection was gone: messages taken back, and new ones.
        const there = new Set(loaded.data.items.map((m) => m.id));
        const oldest = loaded.data.next === null ? 0 : loaded.data.items.at(-1)?.id ?? 0;
        if (!loaded.stale) before.filter((id) => id >= oldest && !there.has(id)).forEach(remove);
        const last = [...messages].reverse().find((m) => m.id > 0)?.id ?? 0;
        if (loaded.data.items.length && loaded.data.items.at(-1)!.id <= last + 1) { loaded.data.items.filter((m) => m.id > last).reverse().forEach((m) => add(m)); seen(); if (early && matchMedia("(hover: hover)").matches && loaded.data.can_chat) text.focus(); return; }
        if (!loaded.data.items.length) return;
      }
      const unsent = messages.filter((m) => m.id < 0).map((m) => [m, drawn.get(m.id)!] as const);
      messages.length = 0; drawn.clear();
      const old = [...loaded.data.items].reverse();
      const nodes = old.map((m) => { const el = line(m); drawn.set(m.id, el); return el; });
      messages.push(...old);
      unsent.forEach(([m, el]) => { messages.push(m); drawn.set(m.id, el); nodes.push(el); });
      lines.replaceChildren(...nodes);
      const note = staleNote(loaded, () => void load());
      top.replaceChildren(...(note ? [note] : []));
      next = loaded.stale ? null : loaded.data.next;
      arrange();
      toEnd(false);
      watch.unobserve(top);
      if (next !== null) watch.observe(top);
      seen();
      if (matchMedia("(hover: hover)").matches && loaded.data.can_chat) text.focus();
    } catch (e) {
      loading = false;
      if (!quiet) { form.hidden = true; lines.replaceChildren(failure(asError(e), () => void load())); }
    }
  }

  drawWho(); drawStatus();
  void load();
  const view = listening({
    message: ((e: Extract<LiveEvent, { type: "message" }>) => {
      if (e.user.handle !== handle) return;
      if (e.message.mine) {
        // Our own message can come back this way before the answer to sending it does.
        const own = messages.find((m) => m.id < 0 && m.text === e.message.text && (m.sticker ?? null) === (e.message.sticker ?? null) && drawn.get(m.id)!.classList.contains("sending"));
        if (own) { settle(own.id, e.message); return; }
      } else {
        showTyping(false);
        reached(0, e.message.id - 1); // whoever answers has read what came before
      }
      add(e.message);
      seen();
    }) as never,
    unsent: ((e: { handle: string; id: number }) => { if (e.handle === handle) remove(e.id); }) as never,
    delivered: ((e: { handle: string; id: number }) => { if (e.handle === handle) reached(e.id, 0); }) as never,
    seen: ((e: { handle: string; id: number }) => { if (e.handle === handle) reached(0, e.id); }) as never,
    typing: ((from: string) => { if (from === handle) showTyping(true); }) as never,
    presence: ((from: string) => { if (from === handle) drawStatus(); }) as never,
    hello: () => void load(true),
    inbox: () => { drawWho(); seen(); },
    visible: seen,
    stickers: () => panel.draw(),
  }, () => { showing = true; talk.handle = handle; drawStatus(); if (messages.length) { toEnd(false); void load(true); } }, () => { showing = false; talk.handle = null; showTyping(false); clearTimeout(seeing); });
  // The keyboard of a phone makes the screen smaller: keep the last message in view.
  new ResizeObserver(() => { if (showing && !loading) toEnd(false); }).observe(form);
  let tall = 0;
  new ResizeObserver(() => { const now = box.clientHeight; if (now < tall) box.scrollTop += tall - now; tall = now; }).observe(box);
  return { title: `Chat with @${handle}`, node, ...view };
}
