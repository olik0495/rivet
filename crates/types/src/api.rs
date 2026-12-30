//! JSON sent between the app and the backend.
use crate::upload::{FileKind, Format};
use serde::{Deserialize, Serialize};

pub const PAGE_SIZE: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UserSummary {
    pub handle: String,
    pub display_name: String,
    /// The id of their profile picture, if they have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Me {
    pub handle: String,
    pub display_name: String,
    pub bio: String,
    pub is_admin: bool,
    pub suspended: bool,
    /// False for accounts from v0.1.0 that only have a key so far.
    #[serde(default)]
    pub has_password: bool,
    /// Whether followers may see when this account is online.
    #[serde(default)]
    pub show_online: bool,
    /// Whether others may see whom this account follows.
    #[serde(default = "yes")]
    pub show_following: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<i64>,
    /// A username a moderator suggests. See [`NewUsername`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rename_to: Option<String>,
}

fn yes() -> bool {
    true
}

/// A new profile picture, or one that was asked for. See [`crate::picture`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    pub jpeg: String,
}

/// The id the server gave a new picture.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PictureId {
    pub picture: i64,
}

/// A random code a phone uses to ask for news while Rivet is closed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotifyToken {
    pub token: String,
}

/// Unread messages, without what they say: the server can't read them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct News {
    /// The newest unread message, or 0.
    pub newest: i64,
    /// Names of the people who wrote, newest first. At most four.
    pub from: Vec<String>,
}

/// `body` is encrypted between the two people. See `rivet_client::chat`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub id: i64,
    /// The sender's handle.
    pub from: String,
    pub body: String,
    pub created_at: i64,
    /// The message this one answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<Quoted>,
    /// Set on answers to a story, which may be gone by now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub story: Option<i64>,
}

/// Without `from` and `body` when the message was taken back.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Quoted {
    pub id: i64,
    pub from: Option<String>,
    pub body: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewMessage {
    pub body: String,
    /// The id of the sticker in this message, so that the server keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sticker: Option<String>,
    /// The id of a message in the same chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<i64>,
    /// The story this answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub story: Option<i64>,
}

/// A new sticker.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct NewSticker {
    /// The encrypted picture. See [`crate::sticker`].
    pub data: String,
    /// The sticker's key, encrypted for the maker alone. It goes into their
    /// collection then. Stickers sent from a keyboard don't.
    #[serde(default)]
    pub body: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveSticker {
    /// The sticker's key, encrypted for the person who saves it.
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedSticker {
    pub id: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StickerData {
    pub data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seen {
    /// The newest message that was on screen.
    pub last: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Switch {
    pub on: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chat {
    pub user: UserSummary,
    pub public_key: String,
    /// False when they no longer follow each other. Old messages stay.
    pub can_chat: bool,
    pub unread: i64,
    /// Empty when every message was deleted.
    pub last: Option<Message>,
    #[serde(default)]
    pub streak: Streak,
}

/// How many days in a row two people have both written to each other. Without
/// `today` it goes out at midnight UTC.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Streak {
    pub days: i64,
    pub today: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Conversation {
    pub user: UserSummary,
    pub public_key: String,
    pub can_chat: bool,
    /// Newest first.
    pub items: Vec<Message>,
    pub next: Option<i64>,
    /// The newest message that reached one of the other person's apps.
    #[serde(default)]
    pub delivered: i64,
    /// The newest message the other person has read.
    #[serde(default)]
    pub read: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub handle: String,
    pub display_name: String,
    pub bio: String,
    pub created_at: i64,
    pub followers: i64,
    pub following: i64,
    pub posts: i64,
    pub is_me: bool,
    pub viewer_follows: bool,
    pub follows_viewer: bool,
    pub viewer_blocks: bool,
    pub blocks_viewer: bool,
    pub suspended: bool,
    /// True when this person doesn't let the viewer see whom they follow.
    #[serde(default)]
    pub following_hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<Banner>,
    /// All likes on their posts together.
    #[serde(default)]
    pub likes: i64,
    /// A suggested username they haven't answered yet. Only moderators see it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rename_to: Option<String>,
}

/// What's on top of a profile. Without one, the app picks colours by username.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Banner {
    /// The address of a picture.
    Url(String),
    /// One of the app's own designs.
    Look(u8),
}

pub const BANNER_LOOKS: u8 = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewBanner {
    Upload(String),
    Look(u8),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewUploads {
    pub files: Vec<NewUpload>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewUpload {
    pub kind: FileKind,
    pub format: Format,
    pub size: i64,
    /// In lowercase hex.
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Uploads {
    /// In the order they were asked for.
    pub files: Vec<UploadPermit>,
}

/// Permission to send one file with PUT and exactly these headers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadPermit {
    pub id: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Photo {
    pub url: String,
    pub width: u32,
    pub height: u32,
}

/// An uploaded photo in a post. The size only reserves room on the screen.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewPhoto {
    pub id: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewVideo {
    pub id: String,
    #[serde(default)]
    pub cover: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Media {
    pub url: String,
    pub poster: Option<String>,
    pub credit: Option<String>,
    /// False when the video is only in feeds, and not in Clips.
    #[serde(default = "yes")]
    pub in_clips: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Post {
    pub id: i64,
    pub author: UserSummary,
    pub body: String,
    /// Present on videos.
    pub media: Option<Media>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub photos: Vec<Photo>,
    pub created_at: i64,
    pub reply_to: Option<i64>,
    pub likes: i64,
    pub replies: i64,
    pub reposts: i64,
    pub quotes: i64,
    pub liked: bool,
    pub reposted: bool,
    /// Present when this post quotes another one.
    pub quoted: Option<Embed>,
}

/// The original inside a quote. `post` is empty when it is unavailable.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Embed {
    pub post: Option<EmbeddedPost>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddedPost {
    pub id: i64,
    pub author: UserSummary,
    pub body: String,
    pub media: Option<Media>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub photos: Vec<Photo>,
    pub created_at: i64,
}

/// One entry in a feed. `post` is empty when the original is unavailable.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeedItem {
    pub item_id: i64,
    pub reposted_by: Option<UserSummary>,
    pub post: Option<Post>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Thread {
    /// Oldest first; the last item is the post that was asked for.
    pub items: Vec<FeedItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signup {
    pub handle: String,
    /// Empty means "same as the username".
    #[serde(default)]
    pub display_name: String,
    /// Missing in v0.1.0, which only had keys.
    #[serde(default)]
    pub password: Option<PasswordLock>,
}

/// What the server keeps for password logins. See `rivet_client::password`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasswordLock {
    /// Proves the password was right. The server stores only a keyed hash.
    pub check: String,
    /// The account's key, locked with the password.
    pub vault: String,
}

impl PasswordLock {
    pub const CHECK_BYTES: usize = 32;
    /// A 24-byte nonce, the 32-byte key and a 16-byte tag.
    pub const VAULT_BYTES: usize = 24 + 32 + 16;
}

/// A username a moderator suggests for someone.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuggestUsername {
    pub username: String,
}

/// The owner agrees to the suggested username. The password lock depends on
/// the username, so accounts with a password send a new one.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewUsername {
    pub username: String,
    #[serde(default)]
    pub password: Option<PasswordLock>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasswordLogin {
    pub username: String,
    pub check: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Vault {
    pub vault: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChallengeRequest {
    pub public_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Challenge {
    pub challenge: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Login {
    pub public_key: String,
    pub challenge: String,
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditProfile {
    pub display_name: String,
    pub bio: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewPost {
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub reply_to: Option<i64>,
    #[serde(default)]
    pub quote_of: Option<i64>,
    #[serde(default)]
    pub media_url: Option<String>,
    #[serde(default)]
    pub poster_url: Option<String>,
    #[serde(default)]
    pub credit: Option<String>,
    // Left out when empty, so that servers from before uploads still answer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub photos: Vec<NewPhoto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<NewVideo>,
    /// Keeps a video out of Clips.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub feed_only: bool,
}

/// How long a story can be seen.
pub const STORY_SECONDS: i64 = 86_400;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Story {
    pub id: i64,
    pub url: String,
    pub cover: Option<String>,
    pub video: bool,
    pub text: String,
    /// How far down the text is, in percent.
    pub place: i64,
    pub created_at: i64,
    pub seen: bool,
    /// How many people saw it. Only its author knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub views: Option<i64>,
}

/// Everything one person shows today, oldest first.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stories {
    pub user: UserSummary,
    /// The viewer may answer: that goes to their chat.
    pub can_chat: bool,
    pub items: Vec<Story>,
}

/// A photo or a video, both by the ids of uploads.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewStory {
    #[serde(default)]
    pub photo: Option<String>,
    #[serde(default)]
    pub video: Option<NewVideo>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub place: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeenStories {
    pub ids: Vec<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    Like,
    Reply,
    Quote,
    Repost,
    Follow,
}

/// Something someone did that concerns the viewer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Activity {
    pub id: i64,
    pub kind: ActivityKind,
    pub user: UserSummary,
    /// The viewer's post that was liked or reposted, or the new reply or quote.
    pub post_id: Option<i64>,
    pub text: String,
    /// The viewer's post this is about was itself an answer.
    pub to_reply: bool,
    pub image: Option<String>,
    /// The viewer's post this is about is in Clips.
    pub is_clip: bool,
    pub created_at: i64,
    pub seen: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Unseen {
    pub count: i64,
}

/// The state after a like, repost, follow or block.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Toggled {
    pub active: bool,
    pub count: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReportReason {
    Spam,
    Harassment,
    Hate,
    Violence,
    Sexual,
    Illegal,
    Copyright,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewReport {
    /// Report either a post or a user.
    #[serde(default)]
    pub post_id: Option<i64>,
    #[serde(default)]
    pub handle: Option<String>,
    pub reason: ReportReason,
    #[serde(default)]
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub id: i64,
    pub reason: String,
    pub detail: String,
    pub created_at: i64,
    pub reporter: String,
    pub subject: String,
    pub subject_suspended: bool,
    pub post_id: Option<i64>,
    pub post_body: Option<String>,
    pub post_media: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub post_photos: Vec<Photo>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AdminAction {
    Dismiss,
    RemovePost,
    SuspendUser,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolveReport {
    pub action: AdminAction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeleteAccount {
    /// Must match the account's own handle.
    pub confirm_handle: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Done {
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorBody {
    /// Stable, machine-readable. See `backend/src/error.rs`.
    pub code: String,
    /// Safe to show to people.
    pub message: String,
}
