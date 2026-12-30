//! Everything the interface may ask the server for. The web side names an
//! operation; only this file decides which address that becomes.
use rivet_types::api::{
    AdminAction, EditProfile, NewBanner, NewPost, NewReport, ResolveReport, Seen, SeenStories, SuggestUsername, Switch,
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    Posts,
    Replies,
    Clips,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Read {
    Home { cursor: Option<i64> },
    Recent { cursor: Option<i64> },
    Popular { cursor: Option<i64> },
    Clips { cursor: Option<i64> },
    Thread { id: i64 },
    Conversation { id: i64, cursor: Option<i64> },
    Activity { cursor: Option<i64> },
    Unseen,
    Stories,
    StoriesOf { handle: String },
    Viewers { id: i64, cursor: Option<i64> },
    Profile { handle: String },
    ProfilePosts { handle: String, tab: Tab, cursor: Option<i64> },
    Followers { handle: String, cursor: Option<i64> },
    Following { handle: String, cursor: Option<i64> },
    SearchPosts { q: String, cursor: Option<i64> },
    SearchUsers { q: String },
    Blocks { cursor: Option<i64> },
    Reports { cursor: Option<i64> },
    Friends { cursor: Option<i64> },
    Chats,
    Stickers,
    Chat { handle: String, cursor: Option<i64> },
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Write {
    Post {
        post: NewPost,
    },
    DeletePost {
        id: i64,
    },
    Like {
        id: i64,
        on: bool,
    },
    Repost {
        id: i64,
        on: bool,
    },
    Follow {
        handle: String,
        on: bool,
    },
    Block {
        handle: String,
        on: bool,
    },
    EditProfile {
        profile: EditProfile,
    },
    Report {
        report: NewReport,
    },
    ResolveReport {
        id: i64,
        action: AdminAction,
    },
    RemovePost {
        id: i64,
    },
    Suspend {
        handle: String,
        on: bool,
    },
    SeenChat {
        handle: String,
        last: i64,
    },
    Unsend {
        id: i64,
    },
    ShowOnline {
        on: bool,
    },
    ShowFollowing {
        on: bool,
    },
    RemovePicture,
    BannerLook {
        look: u8,
    },
    RemoveBanner,
    /// For moderators.
    RemovePictureOf {
        handle: String,
    },
    RemoveBannerOf {
        handle: String,
    },
    SuggestUsername {
        handle: String,
        username: String,
    },
    WithdrawUsername {
        handle: String,
    },
    /// Keeps the current username.
    DeclineUsername,
    SeeActivity {
        last: i64,
    },
    SeenStories {
        ids: Vec<i64>,
    },
    DeleteStory {
        id: i64,
    },
    RemoveStory {
        id: i64,
    },
}

fn encode(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

/// A handle as a single, safe path segment.
fn seg(handle: &str) -> String {
    handle.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(20).collect()
}

fn page(path: String, cursor: Option<i64>) -> String {
    match cursor {
        Some(c) => format!("{path}{}cursor={c}", if path.contains('?') { '&' } else { '?' }),
        None => path,
    }
}

impl Read {
    pub fn path(&self) -> String {
        match self {
            Read::Home { cursor } => page("/v1/feed/home".into(), *cursor),
            Read::Recent { cursor } => page("/v1/feed/recent".into(), *cursor),
            Read::Popular { cursor } => page("/v1/feed/popular".into(), *cursor),
            Read::Clips { cursor } => page("/v1/feed/clips".into(), *cursor),
            Read::Thread { id } => format!("/v1/posts/{id}"),
            Read::Conversation { id, cursor } => page(format!("/v1/posts/{id}/conversation"), *cursor),
            Read::Activity { cursor } => page("/v1/activity".into(), *cursor),
            Read::Unseen => "/v1/activity/unseen".into(),
            Read::Stories => "/v1/stories".into(),
            Read::StoriesOf { handle } => format!("/v1/users/{}/stories", seg(handle)),
            Read::Viewers { id, cursor } => page(format!("/v1/stories/{id}/viewers"), *cursor),
            Read::Profile { handle } => format!("/v1/users/{}", seg(handle)),
            Read::ProfilePosts { handle, tab, cursor } => {
                let tab = match tab {
                    Tab::Posts => "posts",
                    Tab::Replies => "replies",
                    Tab::Clips => "clips",
                };
                page(format!("/v1/users/{}/posts?tab={tab}", seg(handle)), *cursor)
            }
            Read::Followers { handle, cursor } => page(format!("/v1/users/{}/followers", seg(handle)), *cursor),
            Read::Following { handle, cursor } => page(format!("/v1/users/{}/following", seg(handle)), *cursor),
            Read::SearchPosts { q, cursor } => page(format!("/v1/search/posts?q={}", encode(q)), *cursor),
            Read::SearchUsers { q } => format!("/v1/search/users?q={}", encode(q)),
            Read::Blocks { cursor } => page("/v1/blocks".into(), *cursor),
            Read::Reports { cursor } => page("/v1/admin/reports".into(), *cursor),
            Read::Friends { cursor } => page("/v1/friends".into(), *cursor),
            Read::Chats => "/v1/chats".into(),
            Read::Stickers => "/v1/stickers".into(),
            Read::Chat { handle, cursor } => page(format!("/v1/chats/{}", seg(handle)), *cursor),
        }
    }

    /// Only first pages are saved, and never moderation data.
    pub fn is_cacheable(&self) -> bool {
        !self.path().contains("cursor=") && !matches!(self, Read::Reports { .. } | Read::Unseen | Read::Viewers { .. })
    }
}

impl Write {
    pub fn parts(&self) -> Result<(&'static str, String, Option<Value>), serde_json::Error> {
        let toggle = |on: bool| if on { "PUT" } else { "DELETE" };
        Ok(match self {
            Write::Post { post } => ("POST", "/v1/posts".into(), Some(serde_json::to_value(post)?)),
            Write::DeletePost { id } => ("DELETE", format!("/v1/posts/{id}"), None),
            Write::Like { id, on } => (toggle(*on), format!("/v1/posts/{id}/like"), None),
            Write::Repost { id, on } => (toggle(*on), format!("/v1/posts/{id}/repost"), None),
            Write::Follow { handle, on } => (toggle(*on), format!("/v1/users/{}/follow", seg(handle)), None),
            Write::Block { handle, on } => (toggle(*on), format!("/v1/users/{}/block", seg(handle)), None),
            Write::EditProfile { profile } => ("PUT", "/v1/me".into(), Some(serde_json::to_value(profile)?)),
            Write::Report { report } => ("POST", "/v1/reports".into(), Some(serde_json::to_value(report)?)),
            Write::ResolveReport { id, action } => (
                "POST",
                format!("/v1/admin/reports/{id}"),
                Some(serde_json::to_value(ResolveReport { action: *action })?),
            ),
            Write::RemovePost { id } => ("DELETE", format!("/v1/admin/posts/{id}"), None),
            Write::SeenChat { handle, last } => {
                ("PUT", format!("/v1/chats/{}/read", seg(handle)), Some(serde_json::to_value(Seen { last: *last })?))
            }
            Write::Unsend { id } => ("DELETE", format!("/v1/messages/{id}"), None),
            Write::ShowOnline { on } => {
                ("PUT", "/v1/me/online".into(), Some(serde_json::to_value(Switch { on: *on })?))
            }
            Write::ShowFollowing { on } => {
                ("PUT", "/v1/me/following".into(), Some(serde_json::to_value(Switch { on: *on })?))
            }
            Write::RemovePicture => ("DELETE", "/v1/me/picture".into(), None),
            Write::BannerLook { look } => {
                ("PUT", "/v1/me/banner".into(), Some(serde_json::to_value(NewBanner::Look(*look))?))
            }
            Write::RemoveBanner => ("DELETE", "/v1/me/banner".into(), None),
            Write::RemoveBannerOf { handle } => ("DELETE", format!("/v1/admin/users/{}/banner", seg(handle)), None),
            Write::RemovePictureOf { handle } => ("DELETE", format!("/v1/admin/users/{}/picture", seg(handle)), None),
            Write::SuggestUsername { handle, username } => (
                "PUT",
                format!("/v1/admin/users/{}/username", seg(handle)),
                Some(serde_json::to_value(SuggestUsername { username: username.clone() })?),
            ),
            Write::WithdrawUsername { handle } => ("DELETE", format!("/v1/admin/users/{}/username", seg(handle)), None),
            Write::SeeActivity { last } => {
                ("PUT", "/v1/activity".into(), Some(serde_json::to_value(Seen { last: *last })?))
            }
            Write::SeenStories { ids } => {
                ("PUT", "/v1/stories/seen".into(), Some(serde_json::to_value(SeenStories { ids: ids.clone() })?))
            }
            Write::DeleteStory { id } => ("DELETE", format!("/v1/stories/{id}"), None),
            Write::RemoveStory { id } => ("DELETE", format!("/v1/admin/stories/{id}"), None),
            Write::DeclineUsername => ("DELETE", "/v1/me/username".into(), None),
            Write::Suspend { handle, on } => (toggle(*on), format!("/v1/admin/users/{}/suspended", seg(handle)), None),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_cannot_be_escaped() {
        let read = Read::ProfilePosts { handle: "../../admin?x=".into(), tab: Tab::Clips, cursor: Some(5) };
        assert_eq!(read.path(), "/v1/users/adminx/posts?tab=clips&cursor=5");
        assert_eq!(Read::SearchPosts { q: "a&b=c d".into(), cursor: None }.path(), "/v1/search/posts?q=a%26b%3Dc+d");
        assert!(!Read::Home { cursor: Some(1) }.is_cacheable());
        assert!(Read::Home { cursor: None }.is_cacheable());
    }
}
