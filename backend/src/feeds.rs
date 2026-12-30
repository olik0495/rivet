//! Every list of posts. Each feed picks one page of ids through an index, then
//! one shared query fills in authors, originals and the viewer's own state.
use crate::{
    auth::{Viewer, now},
    db::{Db, V},
    error::{ApiError, Res},
    storage::{Storage, reference},
};
use rivet_types::api::{
    Embed, EmbeddedPost, FeedItem, Media, NewPhoto, PAGE_SIZE, Page, Photo, Post, Thread, UserSummary,
};
use serde::Deserialize;

const LIMIT: usize = PAGE_SIZE + 1;
const POPULAR_CANDIDATES: usize = 1000;
const POPULAR_KEPT: usize = 200;
const MAX_ANCESTORS: usize = 10;
/// How many levels of replies below a reply come with it, and how many posts
/// one page of a conversation has at most.
const MAX_DEPTH: usize = 6;
const MAX_CONVERSATION: usize = 120;

/// True in SQL when the viewer (?1) and this user can't see each other.
pub fn blocked(user: &str) -> String {
    format!(
        "(EXISTS (SELECT 1 FROM blocks WHERE blocker_id = ?1 AND blocked_id = {user}) \
         OR EXISTS (SELECT 1 FROM blocks WHERE blocker_id = {user} AND blocked_id = ?1))"
    )
}

/// True in SQL when this user's posts may be shown to the viewer.
pub fn visible_author(user: &str) -> String {
    format!("EXISTS (SELECT 1 FROM users WHERE id = {user} AND status = 0) AND NOT {}", blocked(user))
}

#[derive(Deserialize)]
struct Row {
    item_id: i64,
    ord: i64,
    r_handle: Option<String>,
    r_name: Option<String>,
    r_pic: Option<i64>,
    p_ok: Option<i64>,
    p_id: Option<i64>,
    p_body: Option<String>,
    p_kind: Option<i64>,
    p_media: Option<String>,
    p_poster: Option<String>,
    p_credit: Option<String>,
    p_photos: Option<String>,
    p_created: Option<i64>,
    p_reply_to: Option<i64>,
    likes: Option<i64>,
    replies: Option<i64>,
    reposts: Option<i64>,
    quotes: Option<i64>,
    a_handle: Option<String>,
    a_name: Option<String>,
    a_pic: Option<i64>,
    liked: i64,
    reposted: i64,
    quote_of: Option<i64>,
    q_ok: Option<i64>,
    q_id: Option<i64>,
    q_body: Option<String>,
    q_kind: Option<i64>,
    q_media: Option<String>,
    q_poster: Option<String>,
    q_credit: Option<String>,
    q_photos: Option<String>,
    q_created: Option<i64>,
    qa_handle: Option<String>,
    qa_name: Option<String>,
    qa_pic: Option<i64>,
}

fn user(handle: Option<String>, name: Option<String>, picture: Option<i64>) -> Option<UserSummary> {
    Some(UserSummary { handle: handle?, display_name: name?, picture })
}

fn video(
    files: &Storage,
    kind: Option<i64>,
    url: Option<String>,
    poster: Option<String>,
    credit: Option<String>,
) -> Option<Media> {
    let poster = poster.and_then(|p| files.link(&p));
    Some(Media { url: files.link(&url?)?, poster, credit, in_clips: kind == Some(1) })
}

/// The photos of a post, with addresses that work for a few days.
pub fn photos(files: &Storage, stored: Option<&str>) -> Vec<Photo> {
    let stored: Vec<NewPhoto> = stored.and_then(|text| serde_json::from_str(text).ok()).unwrap_or_default();
    stored
        .into_iter()
        .filter_map(|p| Some(Photo { url: files.link(&reference(&p.id))?, width: p.width, height: p.height }))
        .collect()
}

impl Row {
    fn item(self, files: &Storage) -> FeedItem {
        let quoted = self.quote_of.map(|_| Embed {
            post: (self.q_ok == Some(1))
                .then(|| {
                    Some(EmbeddedPost {
                        id: self.q_id?,
                        author: user(self.qa_handle, self.qa_name, self.qa_pic)?,
                        body: self.q_body.unwrap_or_default(),
                        media: video(files, self.q_kind, self.q_media, self.q_poster, self.q_credit),
                        photos: photos(files, self.q_photos.as_deref()),
                        created_at: self.q_created?,
                    })
                })
                .flatten(),
        });
        let post = (self.p_ok == Some(1))
            .then(|| {
                Some(Post {
                    id: self.p_id?,
                    author: user(self.a_handle, self.a_name, self.a_pic)?,
                    body: self.p_body.unwrap_or_default(),
                    media: video(files, self.p_kind, self.p_media, self.p_poster, self.p_credit),
                    photos: photos(files, self.p_photos.as_deref()),
                    created_at: self.p_created?,
                    reply_to: self.p_reply_to,
                    likes: self.likes?,
                    replies: self.replies?,
                    reposts: self.reposts?,
                    quotes: self.quotes?,
                    liked: self.liked == 1,
                    reposted: self.reposted == 1,
                    quoted,
                })
            })
            .flatten();
        FeedItem { item_id: self.item_id, reposted_by: user(self.r_handle, self.r_name, self.r_pic), post }
    }
}

/// `page` must be a query returning `id, author_id, repost_of, ord`, with the
/// viewer's id as ?1.
async fn fill(db: &Db, page: &str, values: &[V<'_>]) -> Res<Vec<Row>> {
    let sql = format!(
        "WITH page (id, author_id, repost_of, ord) AS MATERIALIZED ({page}) \
         SELECT page.id AS item_id, page.ord, ru.handle AS r_handle, ru.display_name AS r_name, ru.picture AS r_pic, \
           p.id AS p_id, p.body AS p_body, p.kind AS p_kind, p.media_url AS p_media, p.poster_url AS p_poster, p.credit AS p_credit, p.photos AS p_photos, \
           p.created_at AS p_created, p.reply_to AS p_reply_to, p.like_count AS likes, p.reply_count AS replies, \
           p.repost_count AS reposts, p.quote_count AS quotes, p.quote_of, \
           a.handle AS a_handle, a.display_name AS a_name, a.picture AS a_pic, \
           (p.deleted_at IS NULL AND a.status = 0 AND NOT {hidden_author}) AS p_ok, \
           EXISTS (SELECT 1 FROM likes WHERE user_id = ?1 AND post_id = p.id) AS liked, \
           EXISTS (SELECT 1 FROM posts x WHERE x.author_id = ?1 AND x.repost_of = p.id) AS reposted, \
           q.id AS q_id, q.body AS q_body, q.kind AS q_kind, q.media_url AS q_media, q.poster_url AS q_poster, q.credit AS q_credit, q.photos AS q_photos, \
           q.created_at AS q_created, qa.handle AS qa_handle, qa.display_name AS qa_name, qa.picture AS qa_pic, \
           (q.deleted_at IS NULL AND qa.status = 0 AND NOT {hidden_quoted}) AS q_ok \
         FROM page \
         LEFT JOIN users ru ON page.repost_of IS NOT NULL AND ru.id = page.author_id \
         LEFT JOIN posts p ON p.id = COALESCE(page.repost_of, page.id) \
         LEFT JOIN users a ON a.id = p.author_id \
         LEFT JOIN posts q ON q.id = p.quote_of \
         LEFT JOIN users qa ON qa.id = q.author_id \
         ORDER BY page.ord",
        hidden_author = blocked("a.id"),
        hidden_quoted = blocked("qa.id"),
    );
    db.all(&sql, values).await
}

/// Turns up to `LIMIT` rows into a page plus a cursor for the next one.
fn paginate(me: &Viewer, mut rows: Vec<Row>) -> Page<FeedItem> {
    let more = rows.len() > PAGE_SIZE;
    rows.truncate(PAGE_SIZE);
    let next = more.then(|| rows.last().map(|r| r.ord.abs())).flatten();
    let mut seen = std::collections::HashSet::new();
    // The same post can arrive twice, for example posted by one friend and
    // reposted by another. Keep the newest mention.
    let items =
        rows.into_iter().filter(|r| r.p_id.is_none_or(|id| seen.insert(id))).map(|r| r.item(&me.storage)).collect();
    Page { items, next }
}

const NEWEST: i64 = 1 << 53;

pub async fn home(db: &Db, me: &Viewer, cursor: Option<i64>) -> Res<Page<FeedItem>> {
    #[derive(Deserialize)]
    struct Top {
        top: Option<i64>,
    }
    let before = match cursor {
        Some(c) => c,
        None => db.first::<Top>("SELECT MAX(id) AS top FROM posts", &[]).await?.and_then(|t| t.top).unwrap_or(0) + 1,
    };
    // Look at recent ids first and only widen when that didn't fill a page, so
    // following many people stays cheap.
    let page = format!(
        "SELECT p.id, p.author_id, p.repost_of, -p.id FROM \
           (SELECT followee_id AS uid FROM follows WHERE follower_id = ?1 UNION ALL SELECT ?1) f \
         JOIN posts p ON p.id IN (SELECT x.id FROM posts x INDEXED BY posts_author_top \
           WHERE x.author_id = f.uid AND x.id < ?2 AND x.id >= ?3 AND x.reply_to IS NULL AND x.deleted_at IS NULL AND x.kind = 0 \
           ORDER BY x.id DESC LIMIT {LIMIT}) \
         WHERE {} AND (p.repost_of IS NULL OR NOT {}) \
         ORDER BY p.id DESC LIMIT {LIMIT}",
        visible_author("p.author_id"),
        blocked("(SELECT author_id FROM posts WHERE id = p.repost_of)"),
    );
    let mut rows = Vec::new();
    for window in [500, 10_000, NEWEST] {
        let floor = (before - window).max(0);
        rows = fill(db, &page, &[V::I(me.id), V::I(before), V::I(floor)]).await?;
        if rows.len() == LIMIT || floor == 0 {
            break;
        }
    }
    Ok(paginate(me, rows))
}

pub async fn explore_recent(db: &Db, me: &Viewer, cursor: Option<i64>) -> Res<Page<FeedItem>> {
    let page = format!(
        "SELECT p.id, p.author_id, NULL, -p.id FROM posts p INDEXED BY posts_explore \
         WHERE p.id < ?2 AND p.reply_to IS NULL AND p.repost_of IS NULL AND p.deleted_at IS NULL AND p.kind = 0 AND {} \
         ORDER BY p.id DESC LIMIT {LIMIT}",
        visible_author("p.author_id")
    );
    Ok(paginate(me, fill(db, &page, &[V::I(me.id), V::I(cursor.unwrap_or(NEWEST))]).await?))
}

pub async fn clips(db: &Db, me: &Viewer, cursor: Option<i64>) -> Res<Page<FeedItem>> {
    let page = format!(
        "SELECT p.id, p.author_id, NULL, -p.id FROM posts p INDEXED BY posts_clips \
         WHERE p.id < ?2 AND p.kind = 1 AND p.deleted_at IS NULL AND {} \
         ORDER BY p.id DESC LIMIT {LIMIT}",
        visible_author("p.author_id")
    );
    Ok(paginate(me, fill(db, &page, &[V::I(me.id), V::I(cursor.unwrap_or(NEWEST))]).await?))
}

/// The popular list is worked out at most once every ten minutes and stored as
/// a single row. Its cursor is a position in that list.
pub async fn explore_popular(db: &Db, me: &Viewer, cursor: Option<i64>) -> Res<Page<FeedItem>> {
    #[derive(Deserialize)]
    struct Snapshot {
        size: Option<i64>,
        updated_at: Option<i64>,
        ttl: i64,
    }
    let read = "SELECT l.value AS ttl, s.updated_at, json_array_length(s.data) AS size \
                FROM limits l LEFT JOIN snapshots s ON s.name = 'popular' WHERE l.name = 'popular_ttl'";
    let snapshot = db.first::<Snapshot>(read, &[]).await?.ok_or_else(|| ApiError::internal("limits missing"))?;
    let mut size = snapshot.size.unwrap_or(0);
    let start = cursor.unwrap_or(0);
    if start == 0 && snapshot.updated_at.is_none_or(|t| t + snapshot.ttl <= now()) {
        let refresh = format!(
            "INSERT INTO snapshots (name, data, updated_at) \
             SELECT 'popular', json_group_array(id), ?1 FROM (SELECT id FROM \
               (SELECT id, (1 + like_count + reply_count + 2 * repost_count + 2 * quote_count) AS points, \
                       2 + max(0, ?1 - created_at) / 3600 AS age \
                FROM posts INDEXED BY posts_explore \
                WHERE reply_to IS NULL AND repost_of IS NULL AND deleted_at IS NULL AND kind = 0 \
                ORDER BY id DESC LIMIT {POPULAR_CANDIDATES}) \
               ORDER BY points * 100000 / (age * age) DESC, id DESC LIMIT {POPULAR_KEPT}) WHERE true \
             ON CONFLICT (name) DO UPDATE SET data = excluded.data, updated_at = excluded.updated_at"
        );
        let results = db.batch(vec![db.stmt(&refresh, &[V::I(now())])?, db.stmt(read, &[])?]).await?;
        size = crate::db::rows::<Snapshot>(&results[1])?.first().and_then(|s| s.size).unwrap_or(0);
    }
    let end = start + PAGE_SIZE as i64;
    let page = format!(
        "SELECT p.id, p.author_id, NULL, j.key FROM \
           (SELECT key, value FROM json_each((SELECT data FROM snapshots WHERE name = 'popular')) \
            WHERE key >= ?2 AND key < ?3) j \
         JOIN posts p ON p.id = j.value WHERE p.deleted_at IS NULL AND {}",
        visible_author("p.author_id")
    );
    let rows = fill(db, &page, &[V::I(me.id), V::I(start), V::I(end)]).await?;
    Ok(Page { items: rows.into_iter().map(|r| r.item(&me.storage)).collect(), next: (end < size).then_some(end) })
}

pub async fn profile(db: &Db, me: &Viewer, user_id: i64, tab: &str, cursor: Option<i64>) -> Res<Page<FeedItem>> {
    let (index, filter) = match tab {
        "posts" => ("posts_author_top", "p.reply_to IS NULL AND p.kind = 0"),
        "replies" => ("posts_author_replies", "p.reply_to IS NOT NULL"),
        "clips" => ("posts_author_clips", "p.kind = 1"),
        _ => return Err(ApiError::invalid("Unknown profile tab.")),
    };
    let page = format!(
        "SELECT p.id, p.author_id, p.repost_of, -p.id FROM posts p INDEXED BY {index} \
         WHERE p.author_id = ?2 AND p.id < ?3 AND {filter} AND p.deleted_at IS NULL AND {} \
         ORDER BY p.id DESC LIMIT {LIMIT}",
        visible_author("?2")
    );
    Ok(paginate(me, fill(db, &page, &[V::I(me.id), V::I(user_id), V::I(cursor.unwrap_or(NEWEST))]).await?))
}

/// Replies are listed oldest first, so the cursor moves upwards.
pub async fn replies(db: &Db, me: &Viewer, post_id: i64, cursor: Option<i64>) -> Res<Page<FeedItem>> {
    let page = format!(
        "SELECT p.id, p.author_id, NULL, p.id FROM posts p INDEXED BY posts_replies \
         WHERE p.reply_to = ?2 AND p.id > ?3 AND p.reply_to IS NOT NULL AND p.deleted_at IS NULL AND {} \
         ORDER BY p.id LIMIT {LIMIT}",
        visible_author("p.author_id")
    );
    Ok(paginate(me, fill(db, &page, &[V::I(me.id), V::I(post_id), V::I(cursor.unwrap_or(0))]).await?))
}

/// One page of replies together with the replies below them, so that a whole
/// conversation can be drawn at once. The items come in no useful order beyond
/// their ids: `reply_to` says where each one belongs.
pub async fn conversation(db: &Db, me: &Viewer, post_id: i64, cursor: Option<i64>) -> Res<Page<FeedItem>> {
    let page = format!(
        "WITH RECURSIVE down (id, author_id, depth) AS ( \
           SELECT * FROM (SELECT p.id, p.author_id, 0 FROM posts p INDEXED BY posts_replies \
             WHERE p.reply_to = ?2 AND p.id > ?3 AND p.reply_to IS NOT NULL AND p.deleted_at IS NULL AND {seen} \
             ORDER BY p.id LIMIT {LIMIT}) \
           UNION ALL SELECT p.id, p.author_id, down.depth + 1 FROM down CROSS JOIN posts p INDEXED BY posts_replies \
             ON p.reply_to = down.id AND p.reply_to IS NOT NULL \
           WHERE down.depth < {MAX_DEPTH} AND p.deleted_at IS NULL AND {seen} \
           LIMIT {MAX_CONVERSATION}) \
         SELECT id, author_id, NULL, id FROM down",
        seen = visible_author("p.author_id")
    );
    let rows = fill(db, &page, &[V::I(me.id), V::I(post_id), V::I(cursor.unwrap_or(0))]).await?;
    let mut direct: Vec<i64> = rows.iter().filter(|r| r.p_reply_to == Some(post_id)).map(|r| r.item_id).collect();
    let more = direct.len() > PAGE_SIZE;
    direct.truncate(PAGE_SIZE);
    let next = more.then(|| direct.last().copied()).flatten();
    // A reply always has a higher id than what it answers, so one pass is enough.
    let mut kept: std::collections::HashSet<i64> = direct.into_iter().collect();
    let items = rows
        .into_iter()
        .filter(|r| {
            let keep = kept.contains(&r.item_id) || r.p_reply_to.is_some_and(|to| to != post_id && kept.contains(&to));
            keep && {
                kept.insert(r.item_id);
                true
            }
        })
        .map(|r| r.item(&me.storage))
        .collect();
    Ok(Page { items, next })
}

/// A post together with the posts it answers.
pub async fn thread(db: &Db, me: &Viewer, post_id: i64) -> Res<Thread> {
    let page = format!(
        "WITH RECURSIVE up (id, author_id, reply_to, depth) AS ( \
           SELECT id, author_id, reply_to, 0 FROM posts WHERE id = ?2 AND repost_of IS NULL \
           UNION ALL SELECT p.id, p.author_id, p.reply_to, up.depth + 1 FROM up JOIN posts p ON p.id = up.reply_to \
           WHERE up.depth < {MAX_ANCESTORS}) \
         SELECT id, author_id, NULL, -depth FROM up"
    );
    let items: Vec<FeedItem> =
        fill(db, &page, &[V::I(me.id), V::I(post_id)]).await?.into_iter().map(|r| r.item(&me.storage)).collect();
    if items.is_empty() { Err(ApiError::unavailable()) } else { Ok(Thread { items }) }
}

pub async fn single(db: &Db, me: &Viewer, post_id: i64) -> Res<FeedItem> {
    let rows =
        fill(db, "SELECT id, author_id, NULL, 0 FROM posts WHERE id = ?2", &[V::I(me.id), V::I(post_id)]).await?;
    rows.into_iter().next().map(|r| r.item(&me.storage)).ok_or_else(ApiError::unavailable)
}

/// Turns free text into a safe full-text query: quoted words, all required.
fn fts_query(input: &str) -> Option<String> {
    let words: Vec<String> = input
        .chars()
        .take(100)
        .collect::<String>()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .take(6)
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

pub async fn search(db: &Db, me: &Viewer, input: &str, cursor: Option<i64>) -> Res<Page<FeedItem>> {
    let Some(query) = fts_query(input) else { return Ok(Page { items: vec![], next: None }) };
    let page = format!(
        "SELECT p.id, p.author_id, NULL, -p.id FROM posts_fts f JOIN posts p ON p.id = f.rowid \
         WHERE posts_fts MATCH ?2 AND f.rowid < ?3 AND p.deleted_at IS NULL AND {} \
         ORDER BY f.rowid DESC LIMIT {LIMIT}",
        visible_author("p.author_id")
    );
    Ok(paginate(me, fill(db, &page, &[V::I(me.id), V::S(&query), V::I(cursor.unwrap_or(NEWEST))]).await?))
}

#[cfg(test)]
mod tests {
    use super::fts_query;

    #[test]
    fn search_text_cannot_inject_operators() {
        assert_eq!(fts_query("rust \"OR\" body:x* NEAR(").as_deref(), Some("\"rust\"* \"OR\"* \"body\"* \"NEAR\"*"));
        assert_eq!(fts_query("zażółć gęślą").as_deref(), Some("\"zażółć\"* \"gęślą\"*"));
        assert_eq!(fts_query(" - * \" "), None);
    }
}
