//! Stories: a photo or video that everyone may see for a day.
use crate::{
    auth::{Viewer, now},
    chat::friends,
    db::{Db, V, rows},
    error::{ApiError, Res},
    feeds::{blocked, visible_author},
    storage::reference,
    uploads,
};
use rivet_types::{
    api::{NewStory, PAGE_SIZE, Page, STORY_SECONDS, SeenStories, Stories, Story, UserSummary},
    upload::FileKind,
    validate,
};
use serde::Deserialize;
use worker::D1PreparedStatement;

const MAX_LISTED: usize = 200;

#[derive(Deserialize)]
struct Id {
    #[allow(dead_code)]
    id: i64,
}

#[derive(Deserialize)]
struct Row {
    id: i64,
    media: String,
    cover: Option<String>,
    video: i64,
    text: String,
    place: i64,
    view_count: i64,
    created_at: i64,
    seen: i64,
    handle: String,
    display_name: String,
    picture: Option<i64>,
    can_chat: i64,
}

fn columns() -> String {
    format!(
        "s.id, s.media, s.cover, s.video, s.text, s.place, s.view_count, s.created_at, \
    (s.author_id = ?1 OR EXISTS (SELECT 1 FROM story_views WHERE story_id = s.id AND user_id = ?1)) AS seen, \
    u.handle, u.display_name, u.picture, {} AS can_chat",
        friends("u.id")
    )
}

/// Rows of one person have to follow each other.
fn group(me: &Viewer, found: Vec<Row>) -> Vec<Stories> {
    let mut out: Vec<Stories> = Vec::new();
    for row in found {
        let Some(url) = me.storage.link(&reference(&row.media)) else { continue };
        let mine = row.handle == me.handle;
        let story = Story {
            id: row.id,
            url,
            cover: row.cover.and_then(|c| me.storage.link(&reference(&c))),
            video: row.video == 1,
            text: row.text,
            place: row.place,
            created_at: row.created_at,
            seen: row.seen == 1,
            views: mine.then_some(row.view_count),
        };
        match out.last_mut() {
            Some(last) if last.user.handle == row.handle => last.items.push(story),
            _ => out.push(Stories {
                user: UserSummary { handle: row.handle, display_name: row.display_name, picture: row.picture },
                can_chat: row.can_chat == 1,
                items: vec![story],
            }),
        }
    }
    out
}

/// Stories of the viewer and of everyone they follow. The newest come first,
/// and each person's own go from old to new.
pub async fn list(db: &Db, me: &Viewer) -> Res<Page<Stories>> {
    let sql = format!(
        "SELECT {} FROM \
           (SELECT followee_id AS uid FROM follows WHERE follower_id = ?1 UNION ALL SELECT ?1) f \
         JOIN stories s INDEXED BY stories_author ON s.author_id = f.uid AND s.created_at > ?2 \
         JOIN users u ON u.id = s.author_id WHERE {} \
         ORDER BY MAX(s.id) OVER (PARTITION BY s.author_id) DESC, s.id LIMIT {MAX_LISTED}",
        columns(),
        visible_author("s.author_id")
    );
    let items = group(me, db.all(&sql, &[V::I(me.id), V::I(now() - STORY_SECONDS)]).await?);
    Ok(Page { items, next: None })
}

pub async fn of(db: &Db, me: &Viewer, handle: &str) -> Res<Page<Stories>> {
    let sql = format!(
        "SELECT {} FROM users u JOIN stories s INDEXED BY stories_author ON s.author_id = u.id \
         AND s.created_at > ?2 WHERE u.handle = ?3 AND {} ORDER BY s.id",
        columns(),
        visible_author("u.id")
    );
    let handle = handle.to_ascii_lowercase();
    let items = group(me, db.all(&sql, &[V::I(me.id), V::I(now() - STORY_SECONDS), V::S(&handle)]).await?);
    Ok(Page { items, next: None })
}

pub async fn create(db: &Db, me: &Viewer, new: NewStory) -> Res<()> {
    let text = validate::story_text(&new.text)?;
    let (media, cover, kind) = match (&new.photo, &new.video) {
        (Some(photo), None) => (photo, None, FileKind::Photo),
        (None, Some(video)) => (&video.id, video.cover.as_deref(), FileKind::Video),
        _ => return Err(ApiError::invalid("Add a photo or a video.")),
    };
    let mut files = vec![(kind, media.as_str())];
    files.extend(cover.map(|id| (FileKind::Cover, id)));
    let claim = uploads::claim(db, me, &files).await?;
    let story = db.stmt(
        "INSERT INTO stories (author_id, media, cover, video, text, place, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        &[
            V::I(me.id),
            V::S(media),
            V::O(cover),
            V::I((kind == FileKind::Video).into()),
            V::S(&text),
            V::I(new.place.clamp(5, 92).into()),
            V::I(now()),
        ],
    )?;
    me.commit(db, vec![claim, story]).await?;
    Ok(())
}

pub fn remove(db: &Db, id: i64, author: Option<i64>) -> Res<D1PreparedStatement> {
    match author {
        Some(author) => {
            db.stmt("DELETE FROM stories WHERE id = ?1 AND author_id = ?2 RETURNING id", &[V::I(id), V::I(author)])
        }
        None => db.stmt("DELETE FROM stories WHERE id = ?1 RETURNING id", &[V::I(id)]),
    }
}

pub async fn delete(db: &Db, me: &Viewer, id: i64) -> Res<()> {
    let results = me.commit(db, vec![remove(db, id, Some(me.id))?]).await?;
    if rows::<Id>(&results[0])?.is_empty() { Err(ApiError::not_found()) } else { Ok(()) }
}

/// Notes that the viewer saw these. Their own don't count.
pub async fn seen(db: &Db, me: &Viewer, seen: &SeenStories) -> Res<()> {
    if seen.ids.is_empty() || seen.ids.len() > MAX_LISTED {
        return Err(ApiError::invalid("The request couldn't be read."));
    }
    let ids = serde_json::to_string(&seen.ids).map_err(|_| ApiError::internal("ids"))?;
    let sql = format!(
        "INSERT OR IGNORE INTO story_views (story_id, user_id) SELECT s.id, ?1 FROM json_each(?2) j \
         JOIN stories s ON s.id = j.value WHERE s.author_id <> ?1 AND s.created_at > ?3 AND {}",
        visible_author("s.author_id")
    );
    me.commit(db, vec![db.stmt(&sql, &[V::I(me.id), V::S(&ids), V::I(now() - STORY_SECONDS)])?]).await?;
    Ok(())
}

/// Who saw one of the viewer's own stories.
pub async fn viewers(db: &Db, me: &Viewer, id: i64, cursor: Option<i64>) -> Res<Page<UserSummary>> {
    #[derive(Deserialize)]
    struct Seen {
        id: i64,
        handle: String,
        display_name: String,
        picture: Option<i64>,
    }
    let sql = format!(
        "SELECT u.id, u.handle, u.display_name, u.picture FROM stories s JOIN story_views w ON w.story_id = s.id \
         JOIN users u ON u.id = w.user_id \
         WHERE s.id = ?2 AND s.author_id = ?1 AND w.user_id > ?3 AND u.status = 0 AND NOT {} \
         ORDER BY w.user_id LIMIT {}",
        blocked("u.id"),
        PAGE_SIZE + 1
    );
    let mut found: Vec<Seen> = db.all(&sql, &[V::I(me.id), V::I(id), V::I(cursor.unwrap_or(0))]).await?;
    let more = found.len() > PAGE_SIZE;
    found.truncate(PAGE_SIZE);
    let next = more.then(|| found.last().map(|u| u.id)).flatten();
    let items = found
        .into_iter()
        .map(|u| UserSummary { handle: u.handle, display_name: u.display_name, picture: u.picture })
        .collect();
    Ok(Page { items, next })
}

/// Removes what's older than a day. `uploads::sweep` then deletes the files.
pub async fn clean_up(db: &Db) -> Res<()> {
    db.batch(vec![db.stmt("DELETE FROM stories WHERE created_at <= ?1", &[V::I(now() - STORY_SECONDS)])?]).await?;
    Ok(())
}
