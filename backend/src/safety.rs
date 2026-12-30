//! Reports, and the moderator tools that act on them.
use crate::{
    auth::{Viewer, now},
    db::{Db, V, rows},
    error::{ApiError, Res},
    feeds,
    hub::Live,
    posts, stories, users,
};
use rivet_types::{
    api::{AdminAction, NewReport, PAGE_SIZE, Page, Report, SuggestUsername},
    validate,
};
use serde::Deserialize;
use serde_json::json;
use worker::{D1PreparedStatement, Env};

#[derive(Deserialize)]
struct Id {
    id: i64,
}

pub async fn report(db: &Db, me: &Viewer, new: NewReport) -> Res<()> {
    let detail = validate::report_detail(&new.detail)?;
    let (subject, post_id) = match (new.post_id, new.handle.as_deref()) {
        (Some(post), None) => {
            let author: Option<Id> = db
                .first(
                    "SELECT author_id AS id FROM posts WHERE id = ?1 AND repost_of IS NULL AND deleted_at IS NULL",
                    &[V::I(post)],
                )
                .await?;
            (author.ok_or_else(ApiError::unavailable)?.id, post)
        }
        (None, Some(handle)) => (users::profile(db, me, handle).await?.0, 0),
        _ => return Err(ApiError::invalid("Report either a post or an account.")),
    };
    if subject == me.id {
        return Err(ApiError::invalid("You can't report yourself."));
    }
    let reason = serde_json::to_value(new.reason).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
    me.commit(
        db,
        vec![db.stmt(
            "INSERT OR IGNORE INTO reports (reporter_id, subject_id, post_id, reason, detail, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            &[V::I(me.id), V::I(subject), V::I(post_id), V::S(&reason), V::S(&detail), V::I(now())],
        )?],
    )
    .await?;
    Ok(())
}

#[derive(Deserialize)]
struct ReportRow {
    id: i64,
    reason: String,
    detail: String,
    created_at: i64,
    reporter: String,
    subject: String,
    subject_status: i64,
    post_id: i64,
    post_body: Option<String>,
    post_media: Option<String>,
    photos: Option<String>,
}

pub async fn open_reports(db: &Db, me: &Viewer, cursor: Option<i64>) -> Res<Page<Report>> {
    me.require_admin()?;
    let mut found: Vec<ReportRow> = db
        .all(
            &format!(
                "SELECT r.id, r.reason, r.detail, r.created_at, a.handle AS reporter, s.handle AS subject, \
                   s.status AS subject_status, r.post_id, p.body AS post_body, p.media_url AS post_media, p.photos \
                 FROM reports r INDEXED BY reports_open JOIN users a ON a.id = r.reporter_id \
                 JOIN users s ON s.id = r.subject_id LEFT JOIN posts p ON p.id = r.post_id \
                 WHERE r.resolved_at IS NULL AND r.id > ?1 ORDER BY r.id LIMIT {}",
                PAGE_SIZE + 1
            ),
            &[V::I(cursor.unwrap_or(0))],
        )
        .await?;
    let more = found.len() > PAGE_SIZE;
    found.truncate(PAGE_SIZE);
    Ok(Page {
        next: more.then(|| found.last().map(|r| r.id)).flatten(),
        items: found
            .into_iter()
            .map(|r| Report {
                id: r.id,
                reason: r.reason,
                detail: r.detail,
                created_at: r.created_at,
                reporter: r.reporter,
                subject: r.subject,
                subject_suspended: r.subject_status == 1,
                post_id: (r.post_id != 0).then_some(r.post_id),
                post_body: r.post_body,
                post_media: r.post_media.and_then(|url| me.storage.link(&url)),
                post_photos: feeds::photos(&me.storage, r.photos.as_deref()),
            })
            .collect(),
    })
}

fn log(db: &Db, me: &Viewer, action: &str, target: &str) -> Res<D1PreparedStatement> {
    db.stmt(
        "INSERT INTO admin_log (admin_id, action, target, created_at) VALUES (?1, ?2, ?3, ?4)",
        &[V::I(me.id), V::S(action), V::S(target), V::I(now())],
    )
}

fn close(db: &Db, me: &Viewer, resolution: &str, column: &str, value: i64) -> Res<D1PreparedStatement> {
    db.stmt(
        &format!(
            "UPDATE reports INDEXED BY reports_open SET resolution = ?1, resolved_by = ?2, resolved_at = ?3 \
             WHERE resolved_at IS NULL AND {column} = ?4"
        ),
        &[V::S(resolution), V::I(me.id), V::I(now()), V::I(value)],
    )
}

pub async fn resolve(db: &Db, me: &Viewer, report_id: i64, action: AdminAction) -> Res<()> {
    #[derive(Deserialize)]
    struct Open {
        subject_id: i64,
        post_id: i64,
        subject_is_admin: i64,
    }
    me.require_admin()?;
    let open: Open = db
        .first(
            "SELECT r.subject_id, r.post_id, u.is_admin AS subject_is_admin FROM reports r \
             JOIN users u ON u.id = r.subject_id WHERE r.id = ?1 AND r.resolved_at IS NULL",
            &[V::I(report_id)],
        )
        .await?
        .ok_or_else(ApiError::not_found)?;
    let target = format!("report:{report_id} user:{} post:{}", open.subject_id, open.post_id);
    let changes = match action {
        AdminAction::Dismiss => vec![close(db, me, "dismissed", "id", report_id)?, log(db, me, "dismiss", &target)?],
        AdminAction::RemovePost if open.post_id == 0 => {
            return Err(ApiError::invalid("This report is about an account, not a post."));
        }
        AdminAction::RemovePost => vec![
            posts::remove(db, "id = ?2", &[V::I(now()), V::I(open.post_id)])?,
            close(db, me, "removed", "post_id", open.post_id)?,
            log(db, me, "remove_post", &target)?,
        ],
        AdminAction::SuspendUser if open.subject_is_admin == 1 => {
            return Err(ApiError::forbidden("Moderators can't be suspended here."));
        }
        AdminAction::SuspendUser => vec![
            db.stmt("UPDATE users SET status = 1 WHERE id = ?1 AND status = 0", &[V::I(open.subject_id)])?,
            close(db, me, "suspended", "subject_id", open.subject_id)?,
            log(db, me, "suspend", &target)?,
        ],
    };
    me.commit(db, changes).await?;
    Ok(())
}

pub async fn remove_post(db: &Db, me: &Viewer, post_id: i64) -> Res<()> {
    me.require_admin()?;
    let changes = vec![
        posts::remove(db, "id = ?2 AND repost_of IS NULL", &[V::I(now()), V::I(post_id)])?,
        close(db, me, "removed", "post_id", post_id)?,
        log(db, me, "remove_post", &format!("post:{post_id}"))?,
    ];
    let results = me.commit(db, changes).await?;
    if rows::<Id>(&results[0])?.is_empty() { Err(ApiError::not_found()) } else { Ok(()) }
}

pub async fn remove_story(db: &Db, me: &Viewer, story_id: i64) -> Res<()> {
    me.require_admin()?;
    let changes =
        vec![stories::remove(db, story_id, None)?, log(db, me, "remove_story", &format!("story:{story_id}"))?];
    let results = me.commit(db, changes).await?;
    if rows::<Id>(&results[0])?.is_empty() { Err(ApiError::not_found()) } else { Ok(()) }
}

pub async fn remove_picture(db: &Db, me: &Viewer, handle: &str) -> Res<()> {
    me.require_admin()?;
    let (id, _) = users::profile(db, me, handle).await?;
    let mut changes = users::drop_picture(db, id)?;
    changes.push(log(db, me, "remove_picture", &format!("user:{id}"))?);
    me.commit(db, changes).await?;
    Ok(())
}

pub async fn remove_banner(db: &Db, me: &Viewer, handle: &str) -> Res<()> {
    me.require_admin()?;
    let (id, _) = users::profile(db, me, handle).await?;
    me.commit(db, vec![users::drop_banner(db, id)?, log(db, me, "remove_banner", &format!("user:{id}"))?]).await?;
    Ok(())
}

/// Suggests another username, or takes the suggestion back. Nothing changes
/// until the owner agrees: see `users::accept_username`.
pub async fn suggest_username(env: &Env, db: &Db, me: &Viewer, handle: &str, new: Option<SuggestUsername>) -> Res<()> {
    me.require_admin()?;
    let (id, profile) = users::profile(db, me, handle).await?;
    let name = new.map(|n| validate::handle(&n.username)).transpose()?;
    if let Some(name) = &name {
        if profile.suspended {
            return Err(ApiError::invalid("Lift the suspension first, or they can't agree."));
        }
        if *name == profile.handle {
            return Err(ApiError::invalid("That's already their username."));
        }
        let taken: Option<Id> = db
            .first(
                "SELECT 1 AS id WHERE EXISTS (SELECT 1 FROM users WHERE handle = ?1) \
                 OR EXISTS (SELECT 1 FROM retired_handles WHERE handle_hash = ?2 AND user_id IS NOT ?3)",
                &[V::S(name), V::S(&users::handle_hash(env, name)?), V::I(id)],
            )
            .await?;
        if taken.is_some() {
            return Err(ApiError::new(409, "handle_taken", "That username is already taken."));
        }
    }
    let action = if name.is_some() { "suggest_username" } else { "withdraw_username" };
    let change = users::suggest_username(db, id, name.as_deref())?;
    me.commit(db, vec![change, log(db, me, action, &format!("user:{id}"))?]).await?;
    Live(env).push(vec![(id, json!({ "type": "account" }))]).await;
    Ok(())
}

pub async fn set_suspended(db: &Db, me: &Viewer, handle: &str, suspended: bool) -> Res<()> {
    me.require_admin()?;
    let (id, _) = users::profile(db, me, handle).await?;
    if id == me.id {
        return Err(ApiError::invalid("You can't suspend yourself."));
    }
    let (from, to, action) = if suspended { (0, 1, "suspend") } else { (1, 0, "unsuspend") };
    let changes = vec![
        db.stmt(
            "UPDATE users SET status = ?2 WHERE id = ?1 AND status = ?3 AND is_admin = 0 RETURNING id",
            &[V::I(id), V::I(to), V::I(from)],
        )?,
        log(db, me, action, &format!("user:{id}"))?,
    ];
    let results = me.commit(db, changes).await?;
    if rows::<Id>(&results[0])?.is_empty() {
        return Err(ApiError::invalid("Nothing changed. The account may be a moderator, or already in that state."));
    }
    Ok(())
}
