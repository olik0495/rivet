import { Channel, invoke } from "@tauri-apps/api/core";
import type { AppError, ChatMessage, FeedItem, Info, LiveEvent, Loaded, Me, NewPost, Read, Update, Write } from "./types";

export const info = () => invoke<Info>("info");
export const resume = () => invoke<Loaded<Me> | null>("resume");
export const signup = (username: string, password: string) => invoke<Loaded<Me>>("signup", { username, password });
export const login = (username: string, password: string) => invoke<Loaded<Me>>("login", { username, password });
export const setPassword = (password: string) => invoke<Loaded<Me>>("set_password", { password });
export const acceptUsername = (username: string, password: string) => invoke<Loaded<Me>>("accept_username", { username, password });
export const importKey = (backup: string, passphrase: string) => invoke<Loaded<Me>>("import_key", { backup, passphrase });
export const pickBackup = () => invoke<string | null>("pick_backup");
export const exportKey = (handle: string, passphrase: string) => invoke<boolean>("export_key", { handle, passphrase });
export const logout = () => invoke<void>("logout");
export const deleteAccount = (confirmHandle: string) => invoke<void>("delete_account", { confirmHandle });
export const demoLogin = (account: number) => invoke<Loaded<Me>>("demo_login", { account });
export const read = <T>(request: Read) => invoke<Loaded<T>>("read", { request });

/** When something last changed on the server because of this app. What was saved before is out of date. */
let changed = 0;
const SMALL = new Set<Write["kind"]>(["like", "repost", "seen_chat", "seen_stories", "see_activity"]); // `touched` in post.ts puts likes right
const change = async <T>(what: Promise<T>): Promise<T> => { try { return await what; } finally { changed = Date.now(); } };
/** What was on a screen the last time, to show while the real answer is on its way. */
export async function saved<T>(request: Read): Promise<T | null> {
  const old = await invoke<Loaded<T> | null>("saved", { request });
  return old && (old.saved_at ?? 0) * 1000 >= changed ? old.data : null;
}
export const write = <T>(request: Write) => SMALL.has(request.kind) ? invoke<T>("write", { request }) : change(invoke<T>("write", { request }));
export const sendMessage = (handle: string, message: { text?: string | null; sticker?: string | null; reply?: { id: number } | null; story?: number | null }) =>
  invoke<ChatMessage>("send_message", { handle, text: message.text ?? null, sticker: message.sticker ?? null, replyTo: message.reply?.id ?? null, story: message.story ?? null });
export const loadSticker = (reference: string) => invoke<string | null>("sticker", { reference });
export const makeSticker = (data: string, save = true) => invoke<string>("make_sticker", { data, save });
export const cutOut = (rgb: string, width: number, height: number) => invoke<string | null>("cut_out", { rgb, width, height });
export const saveSticker = (reference: string) => invoke<void>("save_sticker", { reference });
export const removeSticker = (reference: string) => invoke<void>("remove_sticker", { reference });
export const loadPicture = (id: number) => invoke<string | null>("picture", { id });
export const setPicture = (data: string) => change(invoke<number>("set_picture", { data }));
export const notify = (name: string) => invoke<boolean>("notify", { name });
export const setNotifications = (on: boolean, ask: boolean) => invoke<boolean>("set_notifications", { on, ask });
export const typing = (handle: string) => invoke<void>("typing", { handle });
export const liveStop = () => invoke<void>("live_stop");
export function liveStart(hear: (event: LiveEvent) => void): Promise<void> {
  const events = new Channel<LiveEvent>();
  events.onmessage = hear;
  return invoke<void>("live_start", { events });
}
export const fileAdd = (id: number, piece: string) => invoke<void>("file_add", { id, piece });
export const fileDrop = (ids: number[]) => invoke<void>("file_drop", { ids });
const hearing = (hear: (part: number) => void) => { const progress = new Channel<number>(); progress.onmessage = hear; return progress; };
export const share = (post: NewPost, photos: { id: number; width: number; height: number }[], video: { id: number; cover: number | null } | null, hear: (part: number) => void) =>
  change(invoke<FeedItem>("share", { post, photos, video, progress: hearing(hear) }));
export const shareStory = (story: { photo: number | null; video: { id: number; cover: number | null } | null; text: string; place: number }, hear: (part: number) => void) =>
  change(invoke<void>("share_story", { ...story, progress: hearing(hear) }));
export const uploadBanner = (id: number, hear: (part: number) => void) => change(invoke<void>("upload_banner", { id, progress: hearing(hear) }));
export const checkClip = (url: string) => invoke<string>("check_clip", { url });
export const checkUpdate = (force: boolean) => invoke<Update | null>("check_update", { force });
export const installUpdate = () => invoke<void>("install_update");
export const openLink = (url: string) => invoke<void>("open_link", { url });

export function asError(e: unknown): AppError {
  if (e && typeof e === "object" && "code" in e && "message" in e) return e as AppError;
  console.error(e);
  return { code: "unknown", message: "Something went wrong. Please try again." };
}
