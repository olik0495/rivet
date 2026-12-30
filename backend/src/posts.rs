use crate::{
    activity,
    auth::{Viewer, now},
    db::{Db, V, opt, rows},
    error::{ApiError, Res},
    feeds::{self, blocked},
    storage, uploads,
};
use rivet_types::{
    api::{FeedItem, NewPost, Toggled},
    media,
    upload::{FileKind, MAX_PHOTOS},
    validate,
};
use serde::Deserialize;
use worker::{D1PreparedStatement, Env};

#[derive(Deserialize)]
struct Id {
    id: i64,
}

#[derive(Deserialize)]
pub struct Count {
    pub count: i64,
}

/// The author of a post the viewer may interact with.
async fn target_author(db: &Db, me: &Viewer, post_id: i64) -> Res<i64> {
    let sql = format!(
        "SELECT p.author_id AS id FROM posts p JOIN users a ON a.id = p.author_id \
         WHERE p.id = ?2 AND p.repost_of IS NULL AND p.deleted_at IS NULL AND a.status = 0 AND NOT {}",
        blocked("p.author_id")
    );
    let found: Option<Id> = db.first(&sql, &[V::I(me.id), V::I(post_id)]).await?;
    found.map(|r| r.id).ok_or_else(ApiError::unavailable)
}

pub async fn create(env: &Env, db: &Db, me: &Viewer, new: NewPost) -> Res<FeedItem> {
    let body = validate::post_body(&new.body)?;
    // A clip is either an uploaded video or a link to one somewhere else.
    let clip = match (&new.video, new.media_url.as_deref()) {
        (Some(_), Some(_)) => return Err(ApiError::invalid("Add either a video or a link to one.")),
        (Some(video), None) => Some((storage::reference(&video.id), video.cover.as_deref().map(storage::reference))),
        (None, Some(url)) => {
            let poster = new.poster_url.as_deref().map(str::trim).filter(|p| !p.is_empty());
            Some((media::clip_url(url)?, poster.map(media::poster_url).transpose()?))
        }
        (None, None) => None,
    };
    let credit = match new.credit.as_deref().map(validate::credit).transpose()? {
        Some(c) if clip.is_some() && !c.is_empty() => Some(c),
        _ => None,
    };
    if clip.is_some() && (new.reply_to.is_some() || new.quote_of.is_some()) {
        return Err(ApiError::invalid("A clip can't also be a reply or a quote."));
    }
    if new.reply_to.is_some() && new.quote_of.is_some() {
        return Err(ApiError::invalid("A post can't be a reply and a quote at once."));
    }
    if new.photos.len() > MAX_PHOTOS || (clip.is_some() && !new.photos.is_empty()) {
        return Err(ApiError::invalid("You can add up to 4 photos, or one video."));
    }
    if new.photos.iter().any(|p| !(1..=10_000).contains(&p.width) || !(1..=10_000).contains(&p.height)) {
        return Err(ApiError::invalid("That photo can't be used."));
    }
    if body.is_empty() && clip.is_none() && new.photos.is_empty() {
        return Err(ApiError::invalid("Write something first."));
    }
    let answered = match new.reply_to.or(new.quote_of) {
        Some(id) => Some(target_author(db, me, id).await?),
        None => None,
    };
    let mut files: Vec<(FileKind, &str)> = new.photos.iter().map(|p| (FileKind::Photo, p.id.as_str())).collect();
    if let Some(video) = &new.video {
        files.push((FileKind::Video, &video.id));
        files.extend(video.cover.as_deref().map(|id| (FileKind::Cover, id)));
    }
    let photos = match new.photos.as_slice() {
        [] => None,
        photos => Some(serde_json::to_string(photos).map_err(|_| ApiError::internal("photos"))?),
    };
    let mut changes = if files.is_empty() { vec![] } else { vec![uploads::claim(db, me, &files).await?] };
    changes.push(db.stmt(
        "INSERT INTO posts (author_id, kind, body, media_url, poster_url, credit, reply_to, quote_of, created_at, photos) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) RETURNING id",
        &[
            V::I(me.id),
            V::I((clip.is_some() && !new.feed_only).into()),
            V::S(&body),
            V::O(clip.as_ref().map(|c| c.0.as_str())),
            V::O(clip.as_ref().and_then(|c| c.1.as_deref())),
            V::O(credit.as_deref()),
            opt(new.reply_to),
            opt(new.quote_of),
            V::I(now()),
            V::O(photos.as_deref()),
        ],
    )?);
    let results = me.commit(db, changes).await?;
    let id = results
        .last()
        .map(rows::<Id>)
        .transpose()?
        .and_then(|r| r.first().map(|r| r.id))
        .ok_or_else(|| ApiError::internal("no id"))?;
    tell(env, me, answered).await;
    feeds::single(db, me, id).await
}

/// Shows the author of a post right away that something happened.
async fn tell(env: &Env, me: &Viewer, author: Option<i64>) {
    if let Some(author) = author.filter(|id| *id != me.id) {
        activity::tell(env, author).await;
    }
}

/// Empties the post but keeps its row, so replies and quotes can say the
/// original is unavailable.
pub fn remove(db: &Db, condition: &str, values: &[V]) -> Res<D1PreparedStatement> {
    db.stmt(
        &format!(
            "UPDATE posts SET deleted_at = ?1, body = '', media_url = NULL, poster_url = NULL, credit = NULL, photos = NULL \
             WHERE deleted_at IS NULL AND {condition} RETURNING id"
        ),
        values,
    )
}

pub async fn delete(db: &Db, me: &Viewer, post_id: i64) -> Res<()> {
    let statement =
        remove(db, "id = ?2 AND author_id = ?3 AND repost_of IS NULL", &[V::I(now()), V::I(post_id), V::I(me.id)])?;
    let results = me.commit(db, vec![statement]).await?;
    if rows::<Id>(&results[0])?.is_empty() { Err(ApiError::not_found()) } else { Ok(()) }
}

async fn toggle(
    db: &Db,
    me: &Viewer,
    change: D1PreparedStatement,
    column: &str,
    post_id: i64,
    on: bool,
) -> Res<Toggled> {
    let count = db.stmt(&format!("SELECT {column} AS count FROM posts WHERE id = ?1"), &[V::I(post_id)])?;
    let results = me.commit(db, vec![change, count]).await?;
    Ok(Toggled { active: on, count: rows::<Count>(&results[1])?.first().map_or(0, |c| c.count) })
}

pub async fn like(env: &Env, db: &Db, me: &Viewer, post_id: i64, on: bool) -> Res<Toggled> {
    let mut author = None;
    let values = [V::I(me.id), V::I(post_id)];
    let change = if on {
        author = Some(target_author(db, me, post_id).await?);
        db.stmt("INSERT OR IGNORE INTO likes (user_id, post_id) VALUES (?1, ?2)", &values)?
    } else {
        db.stmt("DELETE FROM likes WHERE user_id = ?1 AND post_id = ?2", &values)?
    };
    let result = toggle(db, me, change, "like_count", post_id, on).await?;
    tell(env, me, author).await;
    Ok(result)
}

pub async fn repost(env: &Env, db: &Db, me: &Viewer, post_id: i64, on: bool) -> Res<Toggled> {
    let mut author = None;
    let change = if on {
        author = Some(target_author(db, me, post_id).await?);
        db.stmt(
            "INSERT INTO posts (author_id, repost_of, created_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT (author_id, repost_of) WHERE repost_of IS NOT NULL DO NOTHING",
            &[V::I(me.id), V::I(post_id), V::I(now())],
        )?
    } else {
        db.stmt("DELETE FROM posts WHERE author_id = ?1 AND repost_of = ?2", &[V::I(me.id), V::I(post_id)])?
    };
    let result = toggle(db, me, change, "repost_count", post_id, on).await?;
    tell(env, me, author).await;
    Ok(result)
}
