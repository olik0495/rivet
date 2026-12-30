//! Chat between two people who follow each other. The server only ever sees
//! encrypted messages. See `rivet_client::chat`.
use crate::{
    auth::{Viewer, now},
    db::{Db, V, rows},
    error::{ApiError, Res},
    feeds::blocked,
    hub::Live,
    users::{SHOWN_NAME, SHOWN_PICTURE},
};
use rivet_types::api::{Chat, Conversation, Message, NewMessage, PAGE_SIZE, Page, Quoted, Streak, UserSummary};
use serde::Deserialize;
use serde_json::{Value, json};
use worker::Env;

const MAX_CHATS: usize = 100;
const MESSAGES: usize = 40;

/// True in SQL when the viewer (?1) and this user follow each other and may
/// both write.
pub fn friends(user: &str) -> String {
    format!(
        "({user} <> ?1 AND EXISTS (SELECT 1 FROM follows WHERE follower_id = ?1 AND followee_id = {user}) \
         AND EXISTS (SELECT 1 FROM follows WHERE follower_id = {user} AND followee_id = ?1) \
         AND (SELECT COUNT(*) FROM users WHERE id IN (?1, {user}) AND status = 0) = 2)"
    )
}

#[derive(Deserialize)]
struct Peer {
    id: i64,
    handle: String,
    display_name: String,
    picture: Option<i64>,
    public_key: String,
    can_chat: i64,
}

impl Peer {
    fn user(&self) -> UserSummary {
        UserSummary { handle: self.handle.clone(), display_name: self.display_name.clone(), picture: self.picture }
    }
}

async fn peer(db: &Db, me: &Viewer, handle: &str) -> Res<Peer> {
    let sql = format!(
        "SELECT u.id, u.handle, {SHOWN_NAME} AS display_name, {SHOWN_PICTURE} AS picture, u.public_key, {} AS can_chat FROM users u \
         WHERE u.handle = ?2 AND u.id <> ?1 AND u.status < 2 AND NOT {}",
        friends("u.id"),
        blocked("u.id")
    );
    db.first(&sql, &[V::I(me.id), V::S(&handle.to_ascii_lowercase())]).await?.ok_or_else(ApiError::not_found)
}

#[derive(Deserialize)]
struct Row {
    id: i64,
    sender: String,
    body: String,
    created_at: i64,
    reply_to: Option<i64>,
    story_id: Option<i64>,
    quoted_from: Option<String>,
    quoted_body: Option<String>,
}

fn message(row: Row) -> Message {
    let reply = row.reply_to.map(|id| Quoted { id, from: row.quoted_from, body: row.quoted_body });
    Message { id: row.id, from: row.sender, body: row.body, created_at: row.created_at, reply, story: row.story_id }
}

/// A saved streak is over when its last day was before yesterday.
fn streak(days: i64, last: i64) -> Streak {
    let ago = now() / 86_400 - last;
    Streak { days: if ago <= 1 { days } else { 0 }, today: ago == 0 && days > 0 }
}

/// Everyone the viewer has written with, newest first.
pub async fn list(env: &Env, db: &Db, me: &Viewer) -> Res<Page<Chat>> {
    #[derive(Deserialize)]
    struct Listed {
        handle: String,
        display_name: String,
        picture: Option<i64>,
        public_key: String,
        can_chat: i64,
        unread: i64,
        last_id: i64,
        delivered_id: i64,
        streak: i64,
        streak_day: i64,
        id: Option<i64>,
        sender_id: Option<i64>,
        body: Option<String>,
        created_at: Option<i64>,
    }
    let sql = format!(
        "SELECT u.handle, {SHOWN_NAME} AS display_name, {SHOWN_PICTURE} AS picture, u.public_key, {} AS can_chat, c.unread, c.last_id, c.delivered_id, c.streak, c.streak_day, m.id, m.sender_id, m.body, m.created_at \
         FROM chats c JOIN users u ON u.id = c.peer_id LEFT JOIN messages m ON m.id = c.last_id \
         WHERE c.user_id = ?1 AND u.status < 2 AND NOT {} ORDER BY c.last_id DESC LIMIT {MAX_CHATS}",
        friends("u.id"),
        blocked("u.id")
    );
    let found: Vec<Listed> = db.all(&sql, &[V::I(me.id)]).await?;
    // Asking for the list is how an app gets what came while it was closed.
    if let Some(newest) = found.iter().filter(|c| c.unread > 0 && c.delivered_id < c.last_id).map(|c| c.last_id).max() {
        Live(env).push(delivered(db, me.id, &me.handle, newest).await?).await;
    }
    let items = found
        .into_iter()
        .map(|r| {
            let from = if r.sender_id == Some(me.id) { me.handle.clone() } else { r.handle.clone() };
            let last = match (r.id, r.body, r.created_at) {
                (Some(id), Some(body), Some(created_at)) => {
                    Some(Message { id, from, body, created_at, reply: None, story: None })
                }
                _ => None,
            };
            Chat {
                user: UserSummary { handle: r.handle, display_name: r.display_name, picture: r.picture },
                public_key: r.public_key,
                can_chat: r.can_chat == 1,
                unread: r.unread,
                last,
                streak: streak(r.streak, r.streak_day),
            }
        })
        .collect();
    Ok(Page { items, next: None })
}

/// Notes that messages up to `newest` reached this user's app. Returns what to
/// tell the people who sent them.
pub async fn delivered(db: &Db, id: i64, handle: &str, newest: i64) -> Res<Vec<(i64, Value)>> {
    #[derive(Deserialize)]
    struct Got {
        peer_id: i64,
        delivered_id: i64,
    }
    let sql = format!(
        "UPDATE chats SET delivered_id = last_id WHERE user_id = ?1 AND unread > 0 AND delivered_id < last_id \
         AND last_id <= ?2 AND NOT {} RETURNING peer_id, delivered_id",
        blocked("chats.peer_id")
    );
    let got: Vec<Got> = db.all(&sql, &[V::I(id), V::I(newest)]).await?;
    let event = |g: Got| (g.peer_id, json!({ "type": "delivered", "handle": handle, "id": g.delivered_id }));
    Ok(got.into_iter().map(event).collect())
}

/// People the viewer can start a chat with.
pub async fn friend_list(db: &Db, me: &Viewer, cursor: Option<i64>) -> Res<Page<UserSummary>> {
    #[derive(Deserialize)]
    struct Friend {
        id: i64,
        handle: String,
        display_name: String,
        picture: Option<i64>,
    }
    let sql = format!(
        "SELECT u.id, u.handle, u.display_name, u.picture FROM follows f JOIN users u ON u.id = f.followee_id \
         WHERE f.follower_id = ?1 AND f.followee_id > ?2 AND u.status = 0 \
         AND EXISTS (SELECT 1 FROM follows WHERE follower_id = u.id AND followee_id = ?1) \
         ORDER BY f.followee_id LIMIT {}",
        PAGE_SIZE + 1
    );
    let mut found: Vec<Friend> = db.all(&sql, &[V::I(me.id), V::I(cursor.unwrap_or(0))]).await?;
    let more = found.len() > PAGE_SIZE;
    found.truncate(PAGE_SIZE);
    let next = more.then(|| found.last().map(|f| f.id)).flatten();
    let items = found
        .into_iter()
        .map(|f| UserSummary { handle: f.handle, display_name: f.display_name, picture: f.picture })
        .collect();
    Ok(Page { items, next })
}

pub async fn open(db: &Db, me: &Viewer, handle: &str, cursor: Option<i64>) -> Res<Conversation> {
    let peer = peer(db, me, handle).await?;
    let sql = format!(
        "SELECT m.id, s.handle AS sender, m.body, m.created_at, m.reply_to, m.story_id, \
         CASE q.sender_id WHEN m.sender_id THEN s.handle ELSE \
           (SELECT handle FROM users WHERE id = q.sender_id) END AS quoted_from, q.body AS quoted_body \
         FROM messages m JOIN users s ON s.id = m.sender_id \
         LEFT JOIN messages q ON q.id = m.reply_to AND q.low_id = m.low_id AND q.high_id = m.high_id \
         WHERE m.low_id = ?1 AND m.high_id = ?2 AND m.id < ?3 ORDER BY m.id DESC LIMIT {}",
        MESSAGES + 1
    );
    let before = cursor.unwrap_or(1 << 53);
    let mut found: Vec<Row> = db.all(&sql, &[V::I(me.id.min(peer.id)), V::I(me.id.max(peer.id)), V::I(before)]).await?;
    #[derive(Deserialize, Default)]
    struct Seen {
        delivered_id: i64,
        read_id: i64,
    }
    let seen: Option<Seen> = db
        .first(
            "SELECT delivered_id, read_id FROM chats WHERE user_id = ?2 AND peer_id = ?1",
            &[V::I(me.id), V::I(peer.id)],
        )
        .await?;
    let seen = seen.unwrap_or_default();
    let more = found.len() > MESSAGES;
    found.truncate(MESSAGES);
    let next = more.then(|| found.last().map(|m| m.id)).flatten();
    Ok(Conversation {
        user: peer.user(),
        public_key: peer.public_key,
        can_chat: peer.can_chat == 1,
        items: found.into_iter().map(message).collect(),
        next,
        delivered: seen.delivered_id,
        read: seen.read_id,
    })
}

pub async fn send(env: &Env, db: &Db, me: &Viewer, handle: &str, new: NewMessage) -> Res<Message> {
    if !rivet_types::validate::sealed_message(&new.body) {
        return Err(ApiError::invalid("That message couldn't be read."));
    }
    if new.sticker.as_ref().is_some_and(|id| !rivet_types::sticker::is_id(id)) {
        return Err(ApiError::invalid("That sticker couldn't be read."));
    }
    let peer = peer(db, me, handle).await?;
    let created_at = now();
    // Checked again inside the write, in case one of them just unfollowed.
    let insert = db.stmt(
        &format!(
            "INSERT INTO messages (low_id, high_id, sender_id, body, created_at, sticker_id, reply_to, story_id) \
             SELECT MIN(?1, ?2), MAX(?1, ?2), ?1, ?3, ?4, ?5, \
               (SELECT id FROM messages WHERE id = ?6 AND low_id = MIN(?1, ?2) AND high_id = MAX(?1, ?2)), \
               (SELECT id FROM stories WHERE id = ?7 AND author_id = ?2 AND created_at > ?4 - 86400) \
             WHERE {} RETURNING id, story_id",
            friends("?2")
        ),
        &[
            V::I(me.id),
            V::I(peer.id),
            V::S(&new.body),
            V::I(created_at),
            V::O(new.sticker.as_deref()),
            V::I(new.reply_to.unwrap_or(0)),
            V::I(new.story.unwrap_or(0)),
        ],
    )?;
    let own = db.stmt("SELECT display_name, public_key FROM users WHERE id = ?1", &[V::I(me.id)])?;
    // Read after the insert, so it already counts this message.
    let days = db.stmt(
        "SELECT streak, streak_day FROM chats WHERE user_id = ?1 AND peer_id = ?2",
        &[V::I(me.id), V::I(peer.id)],
    )?;
    let mut work = vec![insert, own, days];
    if let Some(id) = new.reply_to {
        work.push(db.stmt(
            "SELECT sender_id, body FROM messages WHERE id = ?3 AND low_id = MIN(?1, ?2) AND high_id = MAX(?1, ?2)",
            &[V::I(me.id), V::I(peer.id), V::I(id)],
        )?);
    }
    let results = me.commit(db, work).await?;
    #[derive(Deserialize)]
    struct Sent {
        id: i64,
        story_id: Option<i64>,
    }
    #[derive(Deserialize)]
    struct Own {
        display_name: String,
        public_key: String,
    }
    #[derive(Deserialize)]
    struct Days {
        streak: i64,
        streak_day: i64,
    }
    let Some(Sent { id, story_id }) = rows(&results[0])?.into_iter().next() else {
        return Err(ApiError::new(403, "not_friends", "You can only chat with people who follow you back."));
    };
    #[derive(Deserialize)]
    struct Original {
        sender_id: i64,
        body: String,
    }
    let original = match results.get(3) {
        Some(found) => rows::<Original>(found)?.into_iter().next(),
        None => None,
    };
    let reply = new.reply_to.zip(original).map(|(id, o)| Quoted {
        id,
        from: Some(if o.sender_id == me.id { me.handle.clone() } else { peer.handle.clone() }),
        body: Some(o.body),
    });
    let sent = Message { id, from: me.handle.clone(), body: new.body, created_at, reply, story: story_id };
    let days =
        rows::<Days>(&results[2])?.into_iter().next().map(|d| streak(d.streak, d.streak_day)).unwrap_or_default();
    if let Some(own) = rows::<Own>(&results[1])?.into_iter().next() {
        let user = UserSummary { handle: me.handle.clone(), display_name: own.display_name, picture: me.picture };
        Live(env)
            .push(vec![
                (peer.id, json!({ "type": "message", "user": user, "public_key": own.public_key, "message": sent, "streak": days })),
                (
                    me.id,
                    json!({ "type": "message", "user": peer.user(), "public_key": peer.public_key, "message": sent, "streak": days }),
                ),
            ])
            .await;
    }
    Ok(sent)
}

/// Notes how far the viewer has read, and tells the other person. The unread
/// count stays when something newer than `seen` has come in.
pub async fn read(env: &Env, db: &Db, me: &Viewer, handle: &str, seen: i64) -> Res<()> {
    let peer = peer(db, me, handle).await?;
    let results = me
        .commit(
            db,
            vec![db.stmt(
                "UPDATE chats SET read_id = MAX(read_id, MIN(?3, last_id)), \
                 delivered_id = MAX(delivered_id, MIN(?3, last_id)), \
                 unread = CASE WHEN last_id <= ?3 THEN 0 ELSE unread END \
                 WHERE user_id = ?1 AND peer_id = ?2 \
                 AND (read_id < MIN(?3, last_id) OR (unread > 0 AND last_id <= ?3)) RETURNING read_id, unread",
                &[V::I(me.id), V::I(peer.id), V::I(seen)],
            )?],
        )
        .await?;
    #[derive(Deserialize)]
    struct Now {
        read_id: i64,
        unread: i64,
    }
    if let Some(now) = rows::<Now>(&results[0])?.into_iter().next() {
        let mut events = vec![(peer.id, json!({ "type": "seen", "handle": me.handle, "id": now.read_id }))];
        if now.unread == 0 {
            events.push((me.id, json!({ "type": "read", "handle": peer.handle })));
        }
        Live(env).push(events).await;
    }
    Ok(())
}

/// Takes back one of the viewer's own messages, for both people.
pub async fn unsend(env: &Env, db: &Db, me: &Viewer, id: i64) -> Res<()> {
    #[derive(Deserialize)]
    struct Pair {
        low_id: i64,
        high_id: i64,
        handle: String,
    }
    let pair: Pair = db
        .first(
            "SELECT m.low_id, m.high_id, u.handle FROM messages m JOIN users u ON u.id = m.low_id + m.high_id - m.sender_id \
             WHERE m.id = ?2 AND m.sender_id = ?1",
            &[V::I(me.id), V::I(id)],
        )
        .await?
        .ok_or_else(ApiError::not_found)?;
    let peer_id = pair.low_id + pair.high_id - me.id;
    let both = "((user_id = ?1 AND peer_id = ?2) OR (user_id = ?2 AND peer_id = ?1))";
    me.commit(
        db,
        vec![
            // Unread messages are always the sender's newest ones.
            db.stmt(
                "UPDATE chats SET unread = unread - 1 WHERE user_id = ?3 AND peer_id = ?1 AND unread > 0 AND unread >= \
                 (SELECT COUNT(*) FROM (SELECT 1 FROM messages WHERE low_id = MIN(?1, ?3) AND high_id = MAX(?1, ?3) \
                  AND id >= ?2 AND sender_id = ?1 LIMIT 100))",
                &[V::I(me.id), V::I(id), V::I(peer_id)],
            )?,
            db.stmt("DELETE FROM messages WHERE id = ?2 AND sender_id = ?1", &[V::I(me.id), V::I(id)])?,
            db.stmt(
                &format!(
                    "UPDATE chats SET last_id = COALESCE((SELECT MAX(id) FROM messages WHERE low_id = ?1 AND high_id = ?2), 0) \
                     WHERE {both} AND last_id = ?3"
                ),
                &[V::I(pair.low_id), V::I(pair.high_id), V::I(id)],
            )?,
        ],
    )
    .await?;
    Live(env)
        .push(vec![
            (peer_id, json!({ "type": "unsent", "handle": me.handle, "id": id })),
            (me.id, json!({ "type": "unsent", "handle": pair.handle, "id": id })),
        ])
        .await;
    Ok(())
}
