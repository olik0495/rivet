//! Who may send which file, and which files can go.
use crate::{
    auth::{Viewer, now},
    db::{Db, V},
    error::{ApiError, Res},
    storage::Storage,
};
use futures_util::future::join_all;
use rivet_types::{
    api::{NewUpload, NewUploads, Uploads},
    upload::{self, FileKind, MAX_PHOTOS},
};
use serde::Deserialize;
use worker::{D1PreparedStatement, Env};

/// Someone writing a post has this long. Whatever is left over is deleted a
/// little later.
const KEEP_WAITING: i64 = 2 * 3600;
const SWEEP_AFTER: i64 = 3 * 3600;
/// A permit works for 15 minutes, and as often as someone likes. A file that's
/// deleted sooner could come back, so it's checked once more later.
const PERMIT_OVER: i64 = 20 * 60;

fn number(kind: FileKind) -> i64 {
    match kind {
        FileKind::Photo => 0,
        FileKind::Video => 1,
        FileKind::Cover => 2,
        FileKind::Banner => 3,
    }
}

/// Notes the files an app wants to send, within the limits, and permits it.
pub async fn permit(env: &Env, db: &Db, me: &Viewer, new: NewUploads) -> Res<Uploads> {
    if !(1..=MAX_PHOTOS).contains(&new.files.len()) {
        return Err(ApiError::invalid("You can add up to 4 photos, or one video."));
    }
    let mut files = Vec::new();
    let mut notes = Vec::new();
    for (n, NewUpload { kind, format, size, sha256 }) in new.files.iter().enumerate() {
        upload::check(*kind, *format, *size)?;
        if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return Err(ApiError::invalid("The request couldn't be read."));
        }
        // Nobody can guess the name, so having a link is the only way in.
        let id = format!("{}.{}", me.unguessable(env, n)?, format.extension());
        files.push(me.storage.permit(&id, *format, *size, sha256)?);
        notes.push(db.stmt(
            "INSERT INTO uploads (id, user_id, kind, size, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            &[V::S(&id), V::I(me.id), V::I(number(*kind)), V::I(*size), V::I(now())],
        )?);
    }
    me.commit(db, notes).await?;
    Ok(Uploads { files })
}

/// Checks that these files arrived, belong to the viewer and are what they
/// claim to be. The statement that comes back marks them as used: it has to
/// run together with whatever uses them.
pub async fn claim(db: &Db, me: &Viewer, wanted: &[(FileKind, &str)]) -> Res<D1PreparedStatement> {
    #[derive(Deserialize)]
    struct Row {
        id: String,
        kind: i64,
        size: i64,
    }
    let missing = || ApiError::new(409, "upload_missing", "The upload didn't finish. Please try again.");
    let ids = serde_json::to_string(&wanted.iter().map(|(_, id)| *id).collect::<Vec<_>>())
        .map_err(|_| ApiError::internal("ids"))?;
    let known: Vec<Row> = db
        .all(
            "SELECT id, kind, size FROM uploads WHERE id IN (SELECT value FROM json_each(?1)) \
             AND user_id = ?2 AND state = 0 AND created_at > ?3",
            &[V::S(&ids), V::I(me.id), V::I(now() - KEEP_WAITING)],
        )
        .await?;
    // Naming a file twice leaves fewer rows than names.
    if known.len() != wanted.len() {
        return Err(missing());
    }
    for (kind, id) in wanted {
        known.iter().find(|r| r.id == *id && r.kind == number(*kind)).ok_or_else(missing)?;
    }
    for (row, found) in known.iter().zip(join_all(known.iter().map(|r| me.storage.look(&r.id))).await) {
        let (format, size) = found?.ok_or_else(missing)?;
        let expected = row.id.rsplit('.').next();
        if size != row.size || format.map(|f| f.extension()) != expected {
            return Err(ApiError::invalid("That file isn't a photo or video Rivet can use."));
        }
    }
    db.stmt("UPDATE uploads SET state = 1 WHERE id IN (SELECT value FROM json_each(?1))", &[V::S(&ids)])
}

/// Deletes files whose post is gone or never came. What fails is tried again
/// the next time.
pub async fn sweep(env: &Env, db: &Db, limit: usize) -> Res<()> {
    #[derive(Deserialize)]
    struct Row {
        id: String,
        created_at: i64,
    }
    let storage = Storage::new(env);
    if !storage.is_on() {
        return Ok(());
    }
    let old: Vec<Row> = db
        .all(
            // What people deleted comes first, however much else is waiting.
            "SELECT * FROM (SELECT id, created_at FROM uploads INDEXED BY uploads_open \
               WHERE state <> 1 AND state = 2 LIMIT ?2) \
             UNION ALL SELECT * FROM (SELECT id, created_at FROM uploads INDEXED BY uploads_open \
               WHERE state <> 1 AND state IN (0, 3) AND created_at < ?1 LIMIT ?2) \
             LIMIT ?2",
            &[V::I(now() - SWEEP_AFTER), V::I(limit as i64)],
        )
        .await?;
    let gone = join_all(old.iter().map(|row| storage.delete(&row.id))).await;
    let mut changes = Vec::new();
    for (row, result) in old.iter().zip(&gone) {
        if result.is_ok() {
            let change = if row.created_at < now() - PERMIT_OVER {
                "DELETE FROM uploads WHERE id = ?1 AND state <> 1"
            } else {
                "UPDATE uploads SET state = 3 WHERE id = ?1 AND state = 2"
            };
            changes.push(db.stmt(change, &[V::S(&row.id)])?);
        }
    }
    if !changes.is_empty() {
        db.batch(changes).await?;
    }
    if gone.iter().all(Result::is_ok) { Ok(()) } else { Err(ApiError::internal("some files couldn't be deleted")) }
}
