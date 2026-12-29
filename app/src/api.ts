import { invoke } from "@tauri-apps/api/core";
import type { AppError, Info, Loaded, Me, Read, Update, Write } from "./types";

export const info = () => invoke<Info>("info");
export const resume = () => invoke<Loaded<Me> | null>("resume");
export const signup = (username: string, password: string) => invoke<Loaded<Me>>("signup", { username, password });
export const login = (username: string, password: string) => invoke<Loaded<Me>>("login", { username, password });
export const setPassword = (password: string) => invoke<Loaded<Me>>("set_password", { password });
export const importKey = (backup: string, passphrase: string) => invoke<Loaded<Me>>("import_key", { backup, passphrase });
export const pickBackup = () => invoke<string | null>("pick_backup");
export const exportKey = (handle: string, passphrase: string) => invoke<boolean>("export_key", { handle, passphrase });
export const logout = () => invoke<void>("logout");
export const deleteAccount = (confirmHandle: string) => invoke<void>("delete_account", { confirmHandle });
export const demoLogin = (account: number) => invoke<Loaded<Me>>("demo_login", { account });
export const read = <T>(request: Read) => invoke<Loaded<T>>("read", { request });
export const write = <T>(request: Write) => invoke<T>("write", { request });
export const checkClip = (url: string) => invoke<string>("check_clip", { url });
export const checkUpdate = (force: boolean) => invoke<Update | null>("check_update", { force });
export const installUpdate = () => invoke<void>("install_update");
export const openLink = (url: string) => invoke<void>("open_link", { url });

export function asError(e: unknown): AppError {
  if (e && typeof e === "object" && "code" in e && "message" in e) return e as AppError;
  console.error(e);
  return { code: "unknown", message: "Something went wrong. Please try again." };
}
