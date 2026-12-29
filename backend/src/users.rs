use crate::{
    auth::{self, Incoming, Signed, Viewer, now},
    db::{Db, V, rows},
    error::{ApiError, Res},
    feeds::blocked,
    hub::Live,
    posts::{self, Count},
};
use rivet_types::{
    api::{
        DeleteAccount, EditProfile, Me, PAGE_SIZE, Page, PasswordLock, PasswordLogin, Profile, Signup, Toggled,
        UserSummary, Vault,
    },
    signing, validate,
};
use serde::Deserialize;
use worker::Env;

/// Keyed with the server's secret. A plain hash of something as short as a
/// handle could be undone by trying them all.
fn handle_hash(env: &Env, handle: &str) -> Res<String> {
    auth::fingerprint(env, "retired-handle", handle)
}

/// Checks the shape of a password lock and returns what gets stored. The check
/// is already as hard to guess as a key; hashing it with the server's secret
/// means a copy of the database can't be used to log in or to guess passwords.
fn stored_lock(env: &Env, handle: &str, lock: &PasswordLock) -> Res<(String, String)> {
    let whole = signing::decode::<{ PasswordLock::CHECK_BYTES }>(&lock.check).is_some()
        && signing::decode::<{ PasswordLock::VAULT_BYTES }>(&lock.vault).is_some();
    if !whole {
        return Err(ApiError::invalid("The password couldn't be read."));
    }
    Ok((password_hash(env, handle, &lock.check)?, lock.vault.clone()))
}

fn password_hash(env: &Env, handle: &str, check: &str) -> Res<String> {
    auth::fingerprint(env, "password", &format!("{handle}\n{check}"))
}

/// Hands out the locked key to whoever knows the password. Every attempt
/// counts towards a daily limit first, in the same transaction.
pub async fn password_login(env: &Env, db: &Db, incoming: &Incoming, login: &PasswordLogin) -> Res<Vault> {
    #[derive(Deserialize)]
    struct Row {
        password_check: Option<String>,
        vault: Option<String>,
    }
    let wrong = || ApiError::new(401, "wrong_password", "Wrong username or password.");
    let handle = validate::handle(&login.username).map_err(|_| wrong())?;
    let day = now() / 86_400;
    let who = |kind: &str, value: &str| auth::fingerprint(env, "login", &format!("{day}\n{kind}\n{value}"));
    let count = "INSERT INTO login_log (day, who, kind, n) VALUES (?1, ?2, ?3, 1) \
                 ON CONFLICT (day, who) DO UPDATE SET n = n + 1";
    let (ip, user) = ("logins_ip_day", "logins_user_day");
    let results = db
        .batch(vec![
            db.stmt(count, &[V::I(day), V::S(&who(ip, &incoming.network)?), V::S(ip)])?,
            db.stmt(count, &[V::I(day), V::S(&who(user, &handle)?), V::S(user)])?,
            db.stmt("SELECT password_check, vault FROM users WHERE handle = ?1", &[V::S(&handle)])?,
        ])
        .await?;
    let row = rows::<Row>(&results[2])?.into_iter().next().ok_or_else(wrong)?;
    let (Some(check), Some(vault)) = (row.password_check, row.vault) else {
        return Err(ApiError::new(
            409,
            "no_password",
            "This account has no password yet. Set one in Settings on the device where you're logged in, or use your backup file.",
        ));
    };
    if password_hash(env, &handle, &login.check)? != check {
        return Err(wrong());
    }
    Ok(Vault { vault })
}

pub async fn set_password(env: &Env, db: &Db, me: &Viewer, lock: PasswordLock) -> Res<()> {
    let (check, vault) = stored_lock(env, &me.handle, &lock)?;
    me.commit(
        db,
        vec![db.stmt(
            "UPDATE users SET password_check = ?2, vault = ?3 WHERE id = ?1",
            &[V::I(me.id), V::S(&check), V::S(&vault)],
        )?],
    )
    .await?;
    Ok(())
}

pub async fn set_show_online(env: &Env, db: &Db, me: &Viewer, on: bool) -> Res<()> {
    let change = db.stmt("UPDATE users SET show_online = ?2 WHERE id = ?1", &[V::I(me.id), V::I(on.into())])?;
    me.commit(db, vec![change]).await?;
    Live(env).show(me.id, &me.handle, on).await;
    Ok(())
}

pub async fn signup(env: &Env, db: &Db, incoming: &Incoming, signed: &Signed) -> Res<Me> {
    let new: Signup = incoming.json()?;
    let handle = validate::handle(&new.handle)?;
    let name = match new.display_name.as_str() {
        "" => new.handle.trim().trim_start_matches('@').to_owned(),
        name => validate::display_name(name)?,
    };
    let lock = new.password.as_ref().map(|lock| stored_lock(env, &handle, lock)).transpose()?;
    let (check, vault) = lock.as_ref().map_or((V::N, V::N), |(check, vault)| (V::S(check), V::S(vault)));
    let day = now() / 86_400;
    let ip = auth::fingerprint(env, "signup-ip", &format!("{day}\n{}", incoming.network))?;
    let count = "INSERT INTO signup_log (day, ip_hash, n) VALUES (?1, ?2, 1) \
                 ON CONFLICT (day, ip_hash) DO UPDATE SET n = n + 1";
    let results = db
        .batch(vec![
            db.stmt("DELETE FROM signup_log WHERE day < ?1", &[V::I(day - 1)])?,
            db.stmt(count, &[V::I(day), V::S("*")])?,
            db.stmt(count, &[V::I(day), V::S(&ip)])?,
            db.stmt(
                "INSERT INTO users (handle, display_name, public_key, created_at, password_check, vault) \
                 SELECT ?1, ?2, ?3, ?4, ?6, ?7 \
                 WHERE NOT EXISTS (SELECT 1 FROM retired_handles WHERE handle_hash = ?5) RETURNING id",
                &[
                    V::S(&handle),
                    V::S(&name),
                    V::S(&signed.public_key),
                    V::I(now()),
                    V::S(&handle_hash(env, &handle)?),
                    check,
                    vault,
                ],
            )?,
        ])
        .await?;
    if rows::<serde_json::Value>(&results[3])?.is_empty() {
        return Err(ApiError::new(409, "handle_taken", "That username is already taken."));
    }
    Ok(Me {
        handle,
        display_name: name,
        bio: String::new(),
        is_admin: false,
        suspended: false,
        has_password: lock.is_some(),
        show_online: true,
    })
}

pub async fn me(db: &Db, viewer: &Viewer) -> Res<Me> {
    #[derive(Deserialize)]
    struct Row {
        display_name: String,
        bio: String,
    }
    let row: Row = db
        .first("SELECT display_name, bio FROM users WHERE id = ?1", &[V::I(viewer.id)])
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Me {
        handle: viewer.handle.clone(),
        display_name: row.display_name,
        bio: row.bio,
        is_admin: viewer.is_admin,
        suspended: viewer.suspended,
        has_password: viewer.has_password,
        show_online: viewer.show_online,
    })
}

pub async fn edit(db: &Db, me: &Viewer, edit: EditProfile) -> Res<Me> {
    let name = validate::display_name(&edit.display_name)?;
    let bio = validate::bio(&edit.bio)?;
    me.commit(
        db,
        vec![db.stmt(
            "UPDATE users SET display_name = ?2, bio = ?3 WHERE id = ?1",
            &[V::I(me.id), V::S(&name), V::S(&bio)],
        )?],
    )
    .await?;
    Ok(Me {
        handle: me.handle.clone(),
        display_name: name,
        bio,
        is_admin: me.is_admin,
        suspended: false,
        has_password: me.has_password,
        show_online: me.show_online,
    })
}

#[derive(Deserialize)]
struct ProfileRow {
    id: i64,
    handle: String,
    display_name: String,
    bio: String,
    status: i64,
    created_at: i64,
    follower_count: i64,
    following_count: i64,
    post_count: i64,
    viewer_follows: i64,
    follows_viewer: i64,
    viewer_blocks: i64,
    blocks_viewer: i64,
}

/// A profile and its internal id. Anyone can still see that a blocked account
/// exists, which is what makes unblocking possible.
pub async fn profile(db: &Db, me: &Viewer, handle: &str) -> Res<(i64, Profile)> {
    let handle = handle.to_ascii_lowercase();
    let row: ProfileRow = db
        .first(
            "SELECT u.id, u.handle, u.display_name, u.bio, u.status, u.created_at, u.follower_count, \
               u.following_count, u.post_count, \
               EXISTS (SELECT 1 FROM follows WHERE follower_id = ?1 AND followee_id = u.id) AS viewer_follows, \
               EXISTS (SELECT 1 FROM follows WHERE follower_id = u.id AND followee_id = ?1) AS follows_viewer, \
               EXISTS (SELECT 1 FROM blocks WHERE blocker_id = ?1 AND blocked_id = u.id) AS viewer_blocks, \
               EXISTS (SELECT 1 FROM blocks WHERE blocker_id = u.id AND blocked_id = ?1) AS blocks_viewer \
             FROM users u WHERE u.handle = ?2 AND u.status < 2",
            &[V::I(me.id), V::S(&handle)],
        )
        .await?
        .ok_or_else(|| ApiError::new(404, "not_found", "There's no account with that username."))?;
    let suspended = row.status == 1;
    let show = !suspended && row.blocks_viewer == 0;
    Ok((
        row.id,
        Profile {
            // A suspended name may be the reason for the suspension.
            display_name: if suspended { "Suspended account".into() } else { row.display_name },
            handle: row.handle,
            bio: if show { row.bio } else { String::new() },
            created_at: row.created_at,
            followers: row.follower_count,
            following: row.following_count,
            posts: row.post_count,
            is_me: row.id == me.id,
            viewer_follows: row.viewer_follows == 1,
            follows_viewer: row.follows_viewer == 1,
            viewer_blocks: row.viewer_blocks == 1,
            blocks_viewer: row.blocks_viewer == 1,
            suspended,
        },
    ))
}

const MAX_FOLLOWING: i64 = 1000;

pub async fn follow(env: &Env, db: &Db, me: &Viewer, handle: &str, on: bool) -> Res<Toggled> {
    let (id, profile) = profile(db, me, handle).await?;
    let values = [V::I(me.id), V::I(id)];
    let change = if on {
        if profile.is_me {
            return Err(ApiError::invalid("You can't follow yourself."));
        }
        if profile.blocks_viewer || profile.viewer_blocks || profile.suspended {
            return Err(ApiError::forbidden("You can't follow this account."));
        }
        let mine: Option<Count> =
            db.first("SELECT following_count AS count FROM users WHERE id = ?1", &[V::I(me.id)]).await?;
        if mine.is_some_and(|c| c.count >= MAX_FOLLOWING) {
            return Err(ApiError::invalid("You can follow up to 1,000 people."));
        }
        db.stmt("INSERT OR IGNORE INTO follows (follower_id, followee_id) VALUES (?1, ?2)", &values)?
    } else {
        db.stmt("DELETE FROM follows WHERE follower_id = ?1 AND followee_id = ?2", &values)?
    };
    let count = db.stmt("SELECT follower_count AS count FROM users WHERE id = ?1", &[V::I(id)])?;
    let results = me.commit(db, vec![change, count]).await?;
    if on {
        Live(env).look(me.id, id, &profile.handle).await;
    }
    Ok(Toggled { active: on, count: rows::<Count>(&results[1])?.first().map_or(0, |c| c.count) })
}

/// Blocking also ends any follow in either direction.
pub async fn block(env: &Env, db: &Db, me: &Viewer, handle: &str, on: bool) -> Res<Toggled> {
    let (id, profile) = profile(db, me, handle).await?;
    if profile.is_me {
        return Err(ApiError::invalid("You can't block yourself."));
    }
    let values = || [V::I(me.id), V::I(id)];
    let changes = if on {
        vec![
            db.stmt("INSERT OR IGNORE INTO blocks (blocker_id, blocked_id) VALUES (?1, ?2)", &values())?,
            db.stmt("DELETE FROM follows WHERE follower_id = ?1 AND followee_id = ?2", &values())?,
            db.stmt("DELETE FROM follows WHERE follower_id = ?2 AND followee_id = ?1", &values())?,
        ]
    } else {
        vec![db.stmt("DELETE FROM blocks WHERE blocker_id = ?1 AND blocked_id = ?2", &values())?]
    };
    me.commit(db, changes).await?;
    if on {
        Live(env).part((me.id, &me.handle), (id, &profile.handle)).await;
    }
    Ok(Toggled { active: on, count: 0 })
}

#[derive(Deserialize)]
struct Listed {
    id: i64,
    handle: String,
    display_name: String,
}

fn user_page(mut rows: Vec<Listed>) -> Page<UserSummary> {
    let more = rows.len() > PAGE_SIZE;
    rows.truncate(PAGE_SIZE);
    let next = more.then(|| rows.last().map(|r| r.id)).flatten();
    Page {
        items: rows.into_iter().map(|r| UserSummary { handle: r.handle, display_name: r.display_name }).collect(),
        next,
    }
}

pub enum List {
    Followers,
    Following,
}

pub async fn list(db: &Db, me: &Viewer, handle: &str, which: List, cursor: Option<i64>) -> Res<Page<UserSummary>> {
    let (id, profile) = profile(db, me, handle).await?;
    if profile.blocks_viewer || profile.suspended {
        return Ok(Page { items: vec![], next: None });
    }
    let (own, other) = match which {
        List::Followers => ("followee_id", "follower_id"),
        List::Following => ("follower_id", "followee_id"),
    };
    let sql = format!(
        "SELECT u.id, u.handle, u.display_name FROM follows f JOIN users u ON u.id = f.{other} \
         WHERE f.{own} = ?2 AND f.{other} > ?3 AND u.status = 0 AND NOT {} ORDER BY f.{other} LIMIT {}",
        blocked("u.id"),
        PAGE_SIZE + 1
    );
    Ok(user_page(db.all(&sql, &[V::I(me.id), V::I(id), V::I(cursor.unwrap_or(0))]).await?))
}

pub async fn blocks(db: &Db, me: &Viewer, cursor: Option<i64>) -> Res<Page<UserSummary>> {
    let sql = format!(
        "SELECT u.id, u.handle, u.display_name FROM blocks b JOIN users u ON u.id = b.blocked_id \
         WHERE b.blocker_id = ?1 AND b.blocked_id > ?2 AND u.status < 2 ORDER BY b.blocked_id LIMIT {}",
        PAGE_SIZE + 1
    );
    Ok(user_page(db.all(&sql, &[V::I(me.id), V::I(cursor.unwrap_or(0))]).await?))
}

/// Finds handles that start with the text, using the unique handle index.
pub async fn search(db: &Db, me: &Viewer, input: &str) -> Res<Page<UserSummary>> {
    let prefix: String = input
        .trim()
        .trim_start_matches('@')
        .to_ascii_lowercase()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(validate::MAX_HANDLE)
        .collect();
    if prefix.is_empty() {
        return Ok(Page { items: vec![], next: None });
    }
    let sql = format!(
        "SELECT u.id, u.handle, u.display_name FROM users u WHERE u.handle >= ?2 AND u.handle < ?2 || '~' \
         AND u.status = 0 AND NOT {} ORDER BY u.handle LIMIT {PAGE_SIZE}",
        blocked("u.id")
    );
    Ok(user_page(db.all(&sql, &[V::I(me.id), V::S(&prefix)]).await?))
}

/// Erases the account's content and personal details. The handle stays
/// reserved as a one-way hash, so nobody can pose as the old owner.
pub async fn delete(env: &Env, db: &Db, me: &Viewer, confirm: DeleteAccount) -> Res<()> {
    if confirm.confirm_handle.trim().trim_start_matches('@').to_ascii_lowercase() != me.handle {
        return Err(ApiError::invalid("Type your own username to confirm."));
    }
    let id = || [V::I(me.id)];
    let removed = || [V::I(now()), V::I(me.id)];
    me.commit(
        db,
        vec![
            db.stmt("DELETE FROM likes WHERE user_id = ?1", &id())?,
            db.stmt("DELETE FROM follows WHERE follower_id = ?1", &id())?,
            db.stmt("DELETE FROM follows WHERE followee_id = ?1", &id())?,
            db.stmt("DELETE FROM blocks WHERE blocker_id = ?1", &id())?,
            db.stmt("DELETE FROM posts WHERE author_id = ?1 AND repost_of IS NOT NULL", &id())?,
            posts::remove(db, "author_id = ?2 AND reply_to IS NULL", &removed())?,
            posts::remove(db, "author_id = ?2 AND reply_to IS NOT NULL", &removed())?,
            db.stmt(
                "DELETE FROM messages WHERE id IN (SELECT m.id FROM chats c JOIN messages m \
                 ON m.low_id = MIN(c.user_id, c.peer_id) AND m.high_id = MAX(c.user_id, c.peer_id) WHERE c.user_id = ?1)",
                &id(),
            )?,
            db.stmt(
                "DELETE FROM chats WHERE peer_id = ?1 AND user_id IN (SELECT peer_id FROM chats WHERE user_id = ?1)",
                &id(),
            )?,
            db.stmt("DELETE FROM chats WHERE user_id = ?1", &id())?,
            db.stmt("UPDATE reports SET detail = '' WHERE reporter_id = ?1", &id())?,
            db.stmt(
                "INSERT OR IGNORE INTO retired_handles (handle_hash) VALUES (?1)",
                &[V::S(&handle_hash(env, &me.handle)?)],
            )?,
            db.stmt(
                "UPDATE users SET status = 2, is_admin = 0, handle = '~' || id, display_name = 'Deleted account', \
                 bio = '', public_key = 'deleted:' || id, password_check = NULL, vault = NULL WHERE id = ?1",
                &id(),
            )?,
            db.stmt("DELETE FROM nonces WHERE user_id = ?1", &id())?,
        ],
    )
    .await?;
    Live(env).drop(me.id).await;
    Ok(())
}
