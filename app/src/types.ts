// Mirrors crates/types/src/api.rs.
export interface User { handle: string; display_name: string; /** The id of their profile picture. */ picture?: number | null }
export interface Me extends User { bio: string; is_admin: boolean; suspended: boolean; has_password?: boolean; show_online?: boolean; show_following?: boolean; /** A username a moderator suggests. */ rename_to?: string | null }
export interface Profile extends User {
  bio: string; created_at: number; followers: number; following: number; posts: number; is_me: boolean;
  viewer_follows: boolean; follows_viewer: boolean; viewer_blocks: boolean; blocks_viewer: boolean; suspended: boolean;
  /** They don't let you see whom they follow. */ following_hidden?: boolean; banner?: Banner | null;
  /** All likes on their posts. Missing in saved copies from older versions. */ likes?: number; /** Only for moderators. */ rename_to?: string | null;
}
export interface Media { url: string; poster: string | null; credit: string | null; /** False when it is only in feeds. */ in_clips?: boolean }
export interface Photo { url: string; width: number; height: number }
/** A picture, or the number of one of our own designs. */
export type Banner = { url: string } | { look: number };
export interface EmbeddedPost { id: number; author: User; body: string; media: Media | null; photos?: Photo[]; created_at: number }
export interface Post extends EmbeddedPost {
  reply_to: number | null; likes: number; replies: number; reposts: number; quotes: number;
  liked: boolean; reposted: boolean; quoted: { post: EmbeddedPost | null } | null;
}
export interface FeedItem { item_id: number; reposted_by: User | null; post: Post | null }
export interface Page<T> { items: T[]; next: number | null }
export interface Toggled { active: boolean; count: number }
export interface Report {
  id: number; reason: string; detail: string; created_at: number; reporter: string; subject: string;
  subject_suspended: boolean; post_id: number | null; post_body: string | null; post_media: string | null; post_photos?: Photo[];
}
/** `text` is null when it can't be read. Messages on their way have ids below zero. */
/** The message that another one answers. */
export interface Quoted { id: number; mine: boolean; text: string | null; sticker?: string | null; /** It was taken back. */ gone?: boolean }
export interface ChatMessage { id: number; mine: boolean; text: string | null; /** The reference of a sticker. */ sticker?: string | null; created_at: number; reply?: Quoted | null; /** The story this answers. */ story?: number | null }
export interface Story { id: number; url: string; cover: string | null; video: boolean; text: string; /** How far down the text is, in percent. */ place: number; created_at: number; seen: boolean; /** Only on your own. */ views?: number }
export interface Stories { user: User; can_chat: boolean; items: Story[] }
export type ActivityKind = "like" | "reply" | "quote" | "repost" | "follow";
export interface Activity { id: number; kind: ActivityKind; user: User; post_id: number | null; text: string; /** About your post: whether that was a reply. */ to_reply: boolean; image: string | null; is_clip: boolean; created_at: number; seen: boolean }
/** Days in a row on which both wrote. Without `today` it goes out at midnight. */
export interface Streak { days: number; today: boolean }
export interface Chat { user: User; can_chat: boolean; unread: number; last: ChatMessage | null; streak?: Streak }
export interface Conversation { user: User; can_chat: boolean; items: ChatMessage[]; next: number | null; /** The newest message that reached them, and the newest they read. */ delivered?: number; read?: number }
export type LiveEvent =
  | { type: "hello"; online: string[] }
  | { type: "offline" | "account" | "renamed" | "activity" }
  | { type: "presence"; handle: string; online: boolean }
  | { type: "typing" | "read"; handle: string }
  | { type: "message"; user: User; message: ChatMessage; streak?: Streak }
  | { type: "unsent" | "delivered" | "seen"; handle: string; id: number };
export interface Info { version: string; debug: boolean; mobile: boolean; server: string; repo_url: string; releases_url: string }
export interface Update { version: string; notes: string; url: string | null }
export interface AppError { code: string; message: string }
export interface Loaded<T> { data: T; stale: AppError | null; saved_at: number | null }
export type Tab = "posts" | "replies" | "clips";
type Cursor = { cursor?: number | null };
export type Read =
  | ({ kind: "home" | "recent" | "popular" | "clips" | "blocks" | "reports" | "friends" | "activity" } & Cursor)
  | { kind: "chats" | "stickers" | "stories" | "unseen" }
  | ({ kind: "chat"; handle: string } & Cursor)
  | { kind: "thread"; id: number }
  | ({ kind: "conversation" | "viewers"; id: number } & Cursor)
  | { kind: "profile" | "stories_of"; handle: string }
  | ({ kind: "profile_posts"; handle: string; tab: Tab } & Cursor)
  | ({ kind: "followers" | "following"; handle: string } & Cursor)
  | ({ kind: "search_posts"; q: string } & Cursor)
  | { kind: "search_users"; q: string };
export interface NewPost {
  body: string; reply_to?: number; quote_of?: number; media_url?: string; poster_url?: string; credit?: string; /** Keeps a video out of Clips. */ feed_only?: boolean;
}
export type Write =
  | { kind: "post"; post: NewPost }
  | { kind: "delete_post" | "remove_post"; id: number }
  | { kind: "like" | "repost"; id: number; on: boolean }
  | { kind: "follow" | "block" | "suspend"; handle: string; on: boolean }
  | { kind: "edit_profile"; profile: { display_name: string; bio: string } }
  | { kind: "seen_chat"; handle: string; last: number }
  | { kind: "unsend" | "delete_story" | "remove_story"; id: number }
  | { kind: "see_activity"; last: number }
  | { kind: "seen_stories"; ids: number[] }
  | { kind: "show_online" | "show_following"; on: boolean }
  | { kind: "remove_picture" | "remove_banner" | "decline_username" }
  | { kind: "suggest_username"; handle: string; username: string }
  | { kind: "banner_look"; look: number }
  | { kind: "remove_picture_of" | "remove_banner_of" | "withdraw_username"; handle: string }
  | { kind: "report"; report: { post_id?: number; handle?: string; reason: string; detail: string } }
  | { kind: "resolve_report"; id: number; action: "dismiss" | "remove_post" | "suspend_user" };
