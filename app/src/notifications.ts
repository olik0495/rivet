// Whether this device tells you about new messages, and telling you.
import { notify, setNotifications } from "./api";
import { state } from "./state";
import { toast } from "./dom";
import { watching } from "./live";
import { go } from "./router";
import type { User } from "./types";

const KEY = "notifications";
const saved = () => localStorage.getItem(KEY);
const save = (on: boolean) => localStorage.setItem(KEY, on ? "on" : "off");

/** On until you switch it off. A phone has to allow it first. */
export const wanted = () => (state.info?.mobile ? saved() === "on" : saved() !== "off");

/** After logging in. A phone shows its question once, the first time. */
export function startNotifications(): void {
  if (!state.info.mobile || saved() === "off") return;
  setNotifications(true, saved() === null).then(save, () => {});
}

export async function switchNotifications(on: boolean): Promise<boolean> {
  const now = await setNotifications(on, true);
  save(now);
  if (on && !now) toast("Your phone doesn't allow it. Allow notifications for Rivet in your phone's settings, then try again.");
  return now;
}

const told = new Map<string, number>();
/** Outside the window, when you're doing something else. One is enough for a burst of messages. */
export function tell(user: User): void {
  if (state.info.mobile || watching()) return;
  if (Date.now() - (told.get(user.handle) ?? 0) < 5000) return;
  told.set(user.handle, Date.now());
  notify(user.display_name).then((clicked) => { if (clicked && state.me) go(`/chat/${user.handle}`); }, () => {});
}
