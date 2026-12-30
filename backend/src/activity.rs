//! The list behind the bell: likes, replies, quotes, reposts and follows.
//! Triggers fill the table; this only reads it.
use crate::{
    auth::{Viewer, now},
    db::{Db, V},
    error::Res,
    feeds::{photos, visible_author},
    hub::Live,
};
use rivet_types::api::{Activity, ActivityKind, PAGE_SIZE, Page, Unseen, UserSummary};
use serde::Deserialize;
use serde_json::json;
use worker::Env;

const KEEP_DAYS: i64 = 60;
const MAX_COUNTED: usize = 100;

pub async fn list(db: &Db, me: &Viewer, cursor: Option<i64>) -> Res<Page<Activity>> {
    #[derive(Deserialize)]
    struct Row {
        at: i64,
        kind: i64,
        handle: String,
        display_name: String,
        picture: Option<i64>,
        post_id: i64,
        text: Option<String>,
        is_reply: Option<i64>,
        poster_url: Option<String>,
        photos: Option<String>,
        is_clip: Option<i64>,
        seen: i64,
    }
    let sql = format!(
        "SELECT x.at, x.kind, u.handle, u.display_name, u.picture, x.post_id, substr(p.body, 1, 200) AS text, \
           mine.reply_to IS NOT NULL AS is_reply, p.poster_url, p.photos, mine.kind = 1 AS is_clip, \
           x.at <= (SELECT activity_seen FROM users WHERE id = ?1) AS seen \
         FROM activity x INDEXED BY activity_newest JOIN users u ON u.id = x.actor_id \
         LEFT JOIN posts p ON x.kind <> 4 AND p.id = x.post_id \
         LEFT JOIN posts mine ON mine.id = CASE x.kind WHEN 1 THEN p.reply_to WHEN 2 THEN p.quote_of ELSE p.id END \
         WHERE x.user_id = ?1 AND x.at < ?2 AND (x.kind = 4 OR p.deleted_at IS NULL) AND {} \
         ORDER BY x.at DESC LIMIT {}",
        visible_author("x.actor_id"),
        PAGE_SIZE + 1
    );
    let mut found: Vec<Row> = db.all(&sql, &[V::I(me.id), V::I(cursor.unwrap_or(1 << 53))]).await?;
    let more = found.len() > PAGE_SIZE;
    found.truncate(PAGE_SIZE);
    let next = more.then(|| found.last().map(|r| r.at)).flatten();
    let items = found
        .into_iter()
        .map(|r| Activity {
            id: r.at,
            kind: match r.kind {
                0 => ActivityKind::Like,
                1 => ActivityKind::Reply,
                2 => ActivityKind::Quote,
                3 => ActivityKind::Repost,
                _ => ActivityKind::Follow,
            },
            user: UserSummary { handle: r.handle, display_name: r.display_name, picture: r.picture },
            post_id: (r.kind != 4).then_some(r.post_id),
            text: r.text.unwrap_or_default(),
            to_reply: r.is_reply == Some(1),
            image: photos(&me.storage, r.photos.as_deref())
                .into_iter()
                .next()
                .map(|p| p.url)
                .or_else(|| me.storage.link(&r.poster_url?)),
            is_clip: r.is_clip == Some(1),
            created_at: r.at / 1000,
            seen: r.seen == 1,
        })
        .collect();
    Ok(Page { items, next })
}

/// How many are new. It stops counting at a hundred.
pub async fn unseen(db: &Db, me: &Viewer) -> Res<Unseen> {
    let sql = format!(
        "SELECT COUNT(*) AS count FROM (SELECT 1 FROM activity x INDEXED BY activity_newest \
         LEFT JOIN posts p ON x.kind <> 4 AND p.id = x.post_id \
         WHERE x.user_id = ?1 AND x.at > (SELECT activity_seen FROM users WHERE id = ?1) \
         AND (x.kind = 4 OR p.deleted_at IS NULL) AND {} LIMIT {MAX_COUNTED})",
        visible_author("x.actor_id")
    );
    Ok(db.first(&sql, &[V::I(me.id)]).await?.unwrap_or(Unseen { count: 0 }))
}

/// The viewer has seen everything up to this one.
pub async fn see(env: &Env, db: &Db, me: &Viewer, last: i64) -> Res<()> {
    let last = last.clamp(0, now() * 1000 + 60_000);
    let change =
        db.stmt("UPDATE users SET activity_seen = MAX(activity_seen, ?2) WHERE id = ?1", &[V::I(me.id), V::I(last)])?;
    me.commit(db, vec![change]).await?;
    tell(env, me.id).await;
    Ok(())
}

/// Lets someone's open apps look again.
pub async fn tell(env: &Env, user: i64) {
    Live(env).push(vec![(user, json!({ "type": "activity" }))]).await;
}

pub async fn clean_up(db: &Db) -> Res<()> {
    let old = (now() - KEEP_DAYS * 86_400) * 1000;
    db.batch(vec![db.stmt("DELETE FROM activity WHERE at < ?1", &[V::I(old)])?]).await?;
    Ok(())
}
