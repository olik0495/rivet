//! Lets a phone find out about new messages while Rivet is closed. It asks
//! with a random code of its own, because the account's key must stay in the
//! phone's protected storage. The code only tells who sent unread messages.
use crate::{
    auth::{self, Viewer, now},
    db::{Db, V},
    error::{ApiError, Res},
    feeds::blocked,
};
use rivet_types::{
    api::{News, NotifyToken},
    signing,
};
use serde::Deserialize;
use worker::Env;

/// Phones per account. The oldest one makes room for a new one.
const MAX_PHONES: usize = 8;
const NAMES: usize = 4;

fn token_hash(env: &Env, token: &NotifyToken) -> Res<String> {
    if signing::decode::<32>(&token.token).is_none() {
        return Err(ApiError::invalid("That isn't a valid code."));
    }
    auth::fingerprint(env, "notify", &token.token)
}

pub async fn set(env: &Env, db: &Db, me: &Viewer, token: &NotifyToken, on: bool) -> Res<()> {
    let hash = token_hash(env, token)?;
    let changes = if on {
        vec![
            db.stmt(
                &format!(
                    "DELETE FROM notify_tokens WHERE token_hash IN (SELECT token_hash FROM notify_tokens \
                     WHERE user_id = ?1 ORDER BY created_at DESC LIMIT -1 OFFSET {})",
                    MAX_PHONES - 1
                ),
                &[V::I(me.id)],
            )?,
            db.stmt(
                "INSERT INTO notify_tokens (token_hash, user_id, created_at) VALUES (?1, ?2, ?3) \
                 ON CONFLICT (token_hash) DO NOTHING",
                &[V::S(&hash), V::I(me.id), V::I(now())],
            )?,
        ]
    } else {
        vec![db.stmt("DELETE FROM notify_tokens WHERE token_hash = ?1 AND user_id = ?2", &[V::S(&hash), V::I(me.id)])?]
    };
    me.commit(db, changes).await?;
    Ok(())
}

pub async fn news(env: &Env, db: &Db, token: &NotifyToken) -> Res<News> {
    #[derive(Deserialize)]
    struct Owner {
        id: i64,
    }
    #[derive(Deserialize)]
    struct Unread {
        name: String,
        last_id: i64,
    }
    let owner: Owner = db
        .first(
            "SELECT u.id FROM notify_tokens t JOIN users u ON u.id = t.user_id WHERE t.token_hash = ?1 AND u.status = 0",
            &[V::S(&token_hash(env, token)?)],
        )
        .await?
        .ok_or_else(|| ApiError::unauthorized("Please log in."))?;
    let sql = format!(
        "SELECT u.display_name AS name, c.last_id FROM chats c JOIN users u ON u.id = c.peer_id \
         WHERE c.user_id = ?1 AND c.unread > 0 AND u.status = 0 AND NOT {} ORDER BY c.last_id DESC LIMIT {NAMES}",
        blocked("u.id")
    );
    let unread: Vec<Unread> = db.all(&sql, &[V::I(owner.id)]).await?;
    Ok(News { newest: unread.first().map_or(0, |u| u.last_id), from: unread.into_iter().map(|u| u.name).collect() })
}
