// What arrives by itself: who is online, new messages, and "typing".
import { asError, liveStart, liveStop, read, saved } from "./api";
import { tell, wanted } from "./notifications";
import { h, toast } from "./dom";
import { forgetScreens } from "./router";
import { state } from "./state";
import type { Chat, ChatMessage, LiveEvent, Page, Streak, User } from "./types";

const online = new Set<string>();
const leaving = new Map<string, ReturnType<typeof setTimeout>>();
let lost: ReturnType<typeof setTimeout> | undefined;

/** Every chat, newest first. Kept up to date while the app is open. */
export let inbox: Chat[] = [];

export const isOnline = (handle: string) => online.has(handle);
export const unread = () => inbox.reduce((n, chat) => n + chat.unread, 0);
const say = (name: string, detail?: unknown) => document.dispatchEvent(new CustomEvent(`rivet:${name}`, { detail }));

/** Whether someone is really looking. A window behind another one doesn't count. */
export const watching = () => !document.hidden && (state.info.mobile || document.hasFocus());

/** Puts the dots of a screen right. Screens that were kept in memory missed what happened meanwhile. */
export function markOnline(root: ParentNode = document, handle?: string): void {
  root.querySelectorAll(handle ? `.avatar[data-user="${handle}"]` : ".avatar").forEach((face) =>
    face.classList.toggle("online", online.has(face.getAttribute("data-user")!)));
}

function setOnline(handle: string, on: boolean): void {
  clearTimeout(leaving.get(handle));
  leaving.delete(handle);
  if (on === online.has(handle)) return;
  if (on) online.add(handle); else online.delete(handle);
  markOnline(document, handle);
  say("presence", handle);
}

/** People drop off for a moment all the time, so a dot goes out a little late. */
function goesOffline(handle: string): void {
  if (!online.has(handle) || leaving.has(handle)) return;
  leaving.set(handle, setTimeout(() => setOnline(handle, false), 3000));
}

/** You no longer see each other, so the dot goes right away. */
export const forget = (handle: string) => setOnline(handle, false);

export async function refreshInbox(): Promise<void> {
  if (!inbox.length) void saved<Page<Chat>>({ kind: "chats" }).then((old) => { if (old?.items.length && !inbox.length) { inbox = old.items; say("inbox"); } }, () => {});
  try {
    inbox = (await read<Page<Chat>>({ kind: "chats" })).data.items;
    say("inbox");
  } catch (e) {
    if (asError(e).code === "logged_out") return;
    say("inbox");
  }
}

/** Files a message under its chat and moves that chat to the top. */
export function file(user: User, message: ChatMessage, streak?: Streak): void {
  const known = inbox.find((c) => c.user.handle === user.handle);
  if (known && streak) { known.streak = streak; say("inbox"); }
  if (known?.last && known.last.id >= message.id) return;
  const chat: Chat = { user, can_chat: true, last: message, unread: message.mine ? 0 : (known?.unread ?? 0) + 1, streak: streak ?? known?.streak };
  inbox = [chat, ...inbox.filter((c) => c !== known)];
  say("inbox");
}

export function clearUnread(handle: string): void {
  const chat = inbox.find((c) => c.user.handle === handle);
  if (chat?.unread) { chat.unread = 0; say("inbox"); }
}

/** What's on screen right now: one chat, or the list of them. Messages show up there by themselves. */
export const talk: { handle: string | null; list: boolean } = { handle: null, list: false };

function hear(event: LiveEvent): void {
  if (!state.me) return;
  switch (event.type) {
    case "hello":
      clearTimeout(lost);
      for (const handle of online) if (!event.online.includes(handle)) goesOffline(handle);
      event.online.forEach((handle) => setOnline(handle, true));
      void refreshInbox();
      say("hello");
      break;
    case "offline":
      clearTimeout(lost);
      lost = setTimeout(() => [...online].forEach(forget), 8000);
      break;
    case "account": case "activity": say(event.type); break;
    case "renamed":
      void refreshInbox();
      forgetScreens();
      break;
    case "presence":
      if (event.online) setOnline(event.handle, true); else goesOffline(event.handle);
      break;
    case "typing": say("typing", event.handle); break;
    case "message":
      file(event.user, event.message, event.streak);
      say("message", event);
      if (event.message.mine || !wanted()) break;
      tell(event.user);
      if ((talk.handle !== event.user.handle && !talk.list) || document.hidden) {
        const text = event.message.sticker ? "Sent a sticker." : event.message.text ?? "New message";
        toast([h("b", null, event.user.display_name), h("span", null, text)], { href: `#/chat/${event.user.handle}`, user: event.user });
      }
      break;
    case "read": clearUnread(event.handle); break;
    case "delivered": case "seen": say(event.type, event); break;
    case "unsent":
      say("unsent", event);
      void refreshInbox();
      break;
  }
}

export function goLive(): void {
  liveStart(hear).catch(() => {});
}

export function endLive(): void {
  clearTimeout(lost);
  leaving.forEach(clearTimeout);
  leaving.clear();
  online.clear();
  inbox = [];
}

// A phone in your pocket isn't online. A window behind another one is.
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) say("visible");
  if (!state.me || !state.info?.mobile) return;
  if (document.hidden) liveStop().catch(() => {}); else goLive();
});
addEventListener("focus", () => say("visible"));
addEventListener("online", () => { if (state.me && !(state.info?.mobile && document.hidden)) goLive(); });
