//! Stickers and everyone's own collection of them. The pictures are encrypted:
//! a sticker's key only travels inside chat messages, and the server never
//! has it. Having the id of a sticker is therefore enough to fetch it.
use crate::{
    auth::{Viewer, now},
    db::{Db, V, rows},
    error::{ApiError, Res},
};
use rivet_types::{
    api::{NewSticker, Page, SaveSticker, SavedSticker, StickerData},
    sticker, validate,
};
use serde_json::Value;

const MAX_SAVED: usize = 200;
/// What one account may add in a day, and have on the server in total.
const MAX_NEW_A_DAY: usize = 40;
const MAX_MADE: usize = 250;

fn check_id(id: &str) -> Res<&str> {
    if sticker::is_id(id) { Ok(id) } else { Err(ApiError::not_found()) }
}

fn check_key(body: &str) -> Res<()> {
    if validate::sealed_message(body) { Ok(()) } else { Err(ApiError::invalid("That sticker couldn't be read.")) }
}

pub async fn create(db: &Db, me: &Viewer, new: NewSticker) -> Res<()> {
    sticker::check_sealed(&new.data)?;
    check_key(&new.body)?;
    let id = sticker::id_of(&new.data);
    let results = me
        .commit(
            db,
            vec![
                db.stmt(
                    &format!(
                        "INSERT INTO stickers (id, maker_id, data, created_at) SELECT ?2, ?1, ?3, ?4 \
                         WHERE (SELECT COUNT(*) FROM saved_stickers WHERE user_id = ?1) < {MAX_SAVED} \
                         AND (SELECT COUNT(*) FROM stickers WHERE maker_id = ?1) < {MAX_MADE} \
                         AND (SELECT COUNT(*) FROM stickers WHERE maker_id = ?1 AND created_at > ?4 - 86400) \
                             < {MAX_NEW_A_DAY} \
                         ON CONFLICT (id) DO NOTHING RETURNING id"
                    ),
                    &[V::I(me.id), V::S(&id), V::S(&new.data), V::I(now())],
                )?,
                db.stmt(
                    "INSERT OR IGNORE INTO saved_stickers (user_id, sticker_id, body, saved_at) \
                     SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM stickers WHERE id = ?2 AND maker_id = ?1)",
                    &[V::I(me.id), V::S(&id), V::S(&new.body), V::I(now())],
                )?,
            ],
        )
        .await?;
    if rows::<Value>(&results[0])?.is_empty() {
        return Err(ApiError::new(
            429,
            "sticker_limited",
            "You've made a lot of stickers. Remove some, or try again tomorrow.",
        ));
    }
    Ok(())
}

pub async fn list(db: &Db, me: &Viewer) -> Res<Page<SavedSticker>> {
    let sql = format!(
        "SELECT sticker_id AS id, body FROM saved_stickers WHERE user_id = ?1 \
         AND EXISTS (SELECT 1 FROM stickers WHERE id = sticker_id) ORDER BY saved_at DESC, sticker_id LIMIT {MAX_SAVED}"
    );
    Ok(Page { items: db.all(&sql, &[V::I(me.id)]).await?, next: None })
}

pub async fn data(db: &Db, id: &str) -> Res<StickerData> {
    db.first("SELECT data FROM stickers WHERE id = ?1", &[V::S(check_id(id)?)]).await?.ok_or_else(ApiError::not_found)
}

pub async fn save(db: &Db, me: &Viewer, id: &str, save: SaveSticker) -> Res<()> {
    check_key(&save.body)?;
    let found: Option<Value> =
        db.first("SELECT 1 AS found FROM stickers WHERE id = ?1", &[V::S(check_id(id)?)]).await?;
    found.ok_or_else(ApiError::not_found)?;
    let results = me
        .commit(
            db,
            vec![db.stmt(
                &format!(
                    "INSERT INTO saved_stickers (user_id, sticker_id, body, saved_at) SELECT ?1, ?2, ?3, ?4 \
                     WHERE (SELECT COUNT(*) FROM saved_stickers WHERE user_id = ?1) < {MAX_SAVED} \
                     ON CONFLICT (user_id, sticker_id) DO UPDATE SET body = ?3, saved_at = ?4 RETURNING sticker_id"
                ),
                &[V::I(me.id), V::S(id), V::S(&save.body), V::I(now())],
            )?],
        )
        .await?;
    if rows::<Value>(&results[0])?.is_empty() {
        return Err(ApiError::invalid(format!("You can save up to {MAX_SAVED} stickers. Remove some first.")));
    }
    Ok(())
}

/// Takes a sticker out of the viewer's collection. Chats keep showing it.
pub async fn forget(db: &Db, me: &Viewer, id: &str) -> Res<()> {
    me.commit(
        db,
        vec![db.stmt(
            "DELETE FROM saved_stickers WHERE user_id = ?1 AND sticker_id = ?2",
            &[V::I(me.id), V::S(check_id(id)?)],
        )?],
    )
    .await?;
    Ok(())
}

/// Removes stickers nobody saved and no message uses any more. New ones get a
/// day, because someone may be about to send them.
pub async fn clean_up(db: &Db) -> Res<()> {
    db.batch(vec![
        db.stmt(
            "DELETE FROM stickers WHERE created_at < ?1 \
             AND NOT EXISTS (SELECT 1 FROM saved_stickers WHERE sticker_id = stickers.id) \
             AND NOT EXISTS (SELECT 1 FROM messages WHERE sticker_id = stickers.id)",
            &[V::I(now() - 86_400)],
        )?,
        db.stmt(
            "DELETE FROM saved_stickers WHERE NOT EXISTS (SELECT 1 FROM stickers WHERE id = saved_stickers.sticker_id)",
            &[],
        )?,
    ])
    .await?;
    Ok(())
}
