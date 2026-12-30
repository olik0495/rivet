use crate::{
    activity,
    auth::{self, Incoming, Signed, Viewer, now},
    db::{Db, V, rows},
    error::{ApiError, Res},
    feeds::blocked,
    hub::Live,
    posts::{self, Count},
    storage::{Storage, reference},
    uploads,
};
use rivet_types::{
    api::{
        BANNER_LOOKS, Banner, DeleteAccount, EditProfile, Me, NewBanner, NewUsername, PAGE_SIZE, Page, PasswordLock,
        PasswordLogin, Picture, PictureId, Profile, Signup, Toggled, UserSummary, Vault,
    },
    picture, signing,
    upload::FileKind,
    validate,
};
use serde::Deserialize;
use serde_json::json;
use worker::{D1PreparedStatement, Env};

/// In SQL, the name of a user `u`. A suspended name may be the reason for the
/// suspension.
pub const SHOWN_NAME: &str = "CASE u.status WHEN 0 THEN u.display_name ELSE 'Suspended account' END";
pub const SHOWN_PICTURE: &str = "CASE u.status WHEN 0 THEN u.picture END";

/// Keyed with the server's secret. A plain hash of something as short as a
/// handle could be undone by trying them all.
pub fn handle_hash(env: &Env, handle: &str) -> Res<String> {
    auth::fingerprint(env, "retired-handle", handle)
}

/// Checks the shape of a password lock and returns what gets stored. The check
/// is already as hard to guess as a key; hashing it with the server's secret, and
/// sealing the vault with it, means that a copy of the database can't be used to
/// log in or to guess passwords.
fn stored_lock(env: &Env, handle: &str, lock: &PasswordLock) -> Res<(String, String)> {
    let whole = signing::decode::<{ PasswordLock::CHECK_BYTES }>(&lock.check).is_some()
        && signing::decode::<{ PasswordLock::VAULT_BYTES }>(&lock.vault).is_some();
    if !whole {
        return Err(ApiError::invalid("The password couldn't be read."));
    }
    Ok((password_hash(env, handle, &lock.check)?, auth::seal(env, handle, &lock.vault)?))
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
    Ok(Vault { vault: auth::unseal(env, &handle, vault)? })
}

/// Vaults from before v0.1.2 were stored as they came in. A few at a time.
pub async fn seal_old_vaults(env: &Env, db: &Db) -> Res<()> {
    #[derive(Deserialize)]
    struct Old {
        id: i64,
        handle: String,
        vault: String,
    }
    let old: Vec<Old> = db
        .all(
            "SELECT id, handle, vault FROM users WHERE vault IS NOT NULL AND substr(vault, 1, 3) <> 's1.' LIMIT 50",
            &[],
        )
        .await?;
    let mut changes = Vec::new();
    for Old { id, handle, vault } in old {
        // Only if it's still the same: the password may change at this moment.
        changes.push(db.stmt(
            "UPDATE users SET vault = ?2 WHERE id = ?1 AND vault = ?3",
            &[V::I(id), V::S(&auth::seal(env, &handle, &vault)?), V::S(&vault)],
        )?);
    }
    if !changes.is_empty() {
        db.batch(changes).await?;
    }
    Ok(())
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

/// Takes the username a moderator suggested. The old one stays reserved: only
/// the same person can get it back.
pub async fn accept_username(env: &Env, db: &Db, me: &Viewer, new: NewUsername) -> Res<Me> {
    let handle = validate::handle(&new.username)?;
    if me.rename_to.as_deref() != Some(handle.as_str()) {
        return Err(ApiError::new(409, "no_rename", "This suggestion was taken back. Your username stays the same."));
    }
    let lock = new.password.as_ref().map(|lock| stored_lock(env, &handle, lock)).transpose()?;
    if me.has_password && lock.is_none() {
        return Err(ApiError::invalid("Enter your password to change your username."));
    }
    let (check, vault) = lock.as_ref().map_or((V::N, V::N), |(check, vault)| (V::S(check), V::S(vault)));
    #[derive(Deserialize)]
    struct Peer {
        peer_id: i64,
    }
    let results = me
        .commit(
            db,
            vec![
                // A name that was never changed was the old username.
                db.stmt(
                    "UPDATE users SET handle = ?2, rename_to = NULL, password_check = ?3, vault = ?4, \
                     display_name = CASE LOWER(display_name) WHEN handle THEN ?2 ELSE display_name END \
                     WHERE id = ?1 AND rename_to = ?2 AND (?4 IS NOT NULL OR vault IS NULL) \
                     AND NOT EXISTS (SELECT 1 FROM retired_handles WHERE handle_hash = ?5 AND user_id IS NOT ?1) \
                     RETURNING id AS peer_id",
                    &[V::I(me.id), V::S(&handle), check, vault, V::S(&handle_hash(env, &handle)?)],
                )?,
                db.stmt(
                    "INSERT OR REPLACE INTO retired_handles (handle_hash, user_id) \
                     SELECT ?3, ?1 WHERE EXISTS (SELECT 1 FROM users WHERE id = ?1 AND handle = ?2)",
                    &[V::I(me.id), V::S(&handle), V::S(&handle_hash(env, &me.handle)?)],
                )?,
                db.stmt("SELECT peer_id FROM chats WHERE user_id = ?1", &[V::I(me.id)])?,
            ],
        )
        .await?;
    if rows::<Peer>(&results[0])?.is_empty() {
        return Err(ApiError::new(409, "handle_taken", "That username is already taken."));
    }
    // Everyone they chat with gets the new name now, and their own apps come
    // back with it.
    let mut told = vec![(me.id, json!({ "type": "account" }))];
    told.extend(rows::<Peer>(&results[2])?.iter().map(|p| (p.peer_id, json!({ "type": "renamed" }))));
    Live(env).push(told).await;
    Live(env).drop(me.id).await;
    let row: Option<Named> = db.first("SELECT display_name, bio FROM users WHERE id = ?1", &[V::I(me.id)]).await?;
    let row = row.ok_or_else(ApiError::not_found)?;
    Ok(Me {
        handle,
        display_name: row.display_name,
        bio: row.bio,
        is_admin: me.is_admin,
        suspended: me.suspended,
        has_password: lock.is_some(),
        show_online: me.show_online,
        show_following: me.show_following,
        picture: me.picture,
        rename_to: None,
    })
}

/// Keeps the current username.
pub async fn decline_username(db: &Db, me: &Viewer) -> Res<()> {
    me.commit(db, vec![suggest_username(db, me.id, None)?]).await?;
    Ok(())
}

pub fn suggest_username(db: &Db, id: i64, handle: Option<&str>) -> Res<D1PreparedStatement> {
    db.stmt("UPDATE users SET rename_to = ?2 WHERE id = ?1", &[V::I(id), V::O(handle)])
}

pub async fn set_show_online(env: &Env, db: &Db, me: &Viewer, on: bool) -> Res<()> {
    let change = db.stmt("UPDATE users SET show_online = ?2 WHERE id = ?1", &[V::I(me.id), V::I(on.into())])?;
    me.commit(db, vec![change]).await?;
    Live(env).show(me.id, &me.handle, on).await;
    Ok(())
}

pub async fn set_show_following(db: &Db, me: &Viewer, on: bool) -> Res<()> {
    let change = db.stmt("UPDATE users SET show_following = ?2 WHERE id = ?1", &[V::I(me.id), V::I(on.into())])?;
    me.commit(db, vec![change]).await?;
    Ok(())
}

/// Replaces the viewer's picture. It gets a new id, so nobody keeps the old one.
pub async fn set_picture(db: &Db, me: &Viewer, new: Picture) -> Res<PictureId> {
    picture::check(&new.jpeg)?;
    let results = me
        .commit(
            db,
            vec![
                db.stmt("DELETE FROM pictures WHERE user_id = ?1", &[V::I(me.id)])?,
                db.stmt("INSERT INTO pictures (user_id, jpeg) VALUES (?1, ?2)", &[V::I(me.id), V::S(&new.jpeg)])?,
                db.stmt(
                    "UPDATE users SET picture = (SELECT id FROM pictures WHERE user_id = ?1) WHERE id = ?1 \
                     RETURNING picture",
                    &[V::I(me.id)],
                )?,
            ],
        )
        .await?;
    rows::<PictureId>(&results[2])?.into_iter().next().ok_or_else(|| ApiError::internal("no picture id"))
}

/// Takes a user's picture away. Used by the owner and by moderators.
pub fn drop_picture(db: &Db, id: i64) -> Res<Vec<D1PreparedStatement>> {
    Ok(vec![
        db.stmt("DELETE FROM pictures WHERE user_id = ?1", &[V::I(id)])?,
        db.stmt("UPDATE users SET picture = NULL WHERE id = ?1", &[V::I(id)])?,
    ])
}

pub async fn remove_picture(db: &Db, me: &Viewer) -> Res<()> {
    me.commit(db, drop_picture(db, me.id)?).await?;
    Ok(())
}

const LOOK: &str = "look:";

pub async fn set_banner(db: &Db, me: &Viewer, new: NewBanner) -> Res<()> {
    let (banner, mut changes) = match new {
        NewBanner::Look(n) if n < BANNER_LOOKS => (format!("{LOOK}{n}"), vec![]),
        NewBanner::Look(_) => return Err(ApiError::invalid("That banner doesn't exist.")),
        NewBanner::Upload(id) => {
            let claim = uploads::claim(db, me, &[(FileKind::Banner, &id)]).await?;
            (id, vec![claim])
        }
    };
    changes.push(db.stmt("UPDATE users SET banner = ?2 WHERE id = ?1", &[V::I(me.id), V::S(&banner)])?);
    me.commit(db, changes).await?;
    Ok(())
}

pub fn drop_banner(db: &Db, id: i64) -> Res<D1PreparedStatement> {
    db.stmt("UPDATE users SET banner = NULL WHERE id = ?1", &[V::I(id)])
}

pub async fn remove_banner(db: &Db, me: &Viewer) -> Res<()> {
    me.commit(db, vec![drop_banner(db, me.id)?]).await?;
    Ok(())
}

fn shown_banner(storage: &Storage, stored: &str) -> Option<Banner> {
    match stored.strip_prefix(LOOK) {
        Some(n) => n.parse().ok().map(Banner::Look),
        None => storage.link(&reference(stored)).map(Banner::Url),
    }
}

/// One picture, for anyone who may see its owner.
pub async fn picture(db: &Db, me: &Viewer, id: i64) -> Res<Picture> {
    let sql = format!(
        "SELECT p.jpeg FROM pictures p JOIN users u ON u.id = p.user_id \
         WHERE p.id = ?2 AND u.status = 0 AND NOT {}",
        blocked("u.id")
    );
    db.first(&sql, &[V::I(me.id), V::I(id)]).await?.ok_or_else(ApiError::not_found)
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
        show_following: true,
        picture: None,
        rename_to: None,
    })
}

#[derive(Deserialize)]
struct Named {
    display_name: String,
    bio: String,
}

pub async fn me(db: &Db, viewer: &Viewer) -> Res<Me> {
    let row: Named = db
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
        show_following: viewer.show_following,
        picture: viewer.picture,
        rename_to: viewer.rename_to.clone(),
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
        show_following: me.show_following,
        picture: me.picture,
        rename_to: me.rename_to.clone(),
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
    show_following: i64,
    picture: Option<i64>,
    banner: Option<String>,
    like_count: i64,
    rename_to: Option<String>,
}

/// A profile and its internal id. Anyone can still see that a blocked account
/// exists, which is what makes unblocking possible.
pub async fn profile(db: &Db, me: &Viewer, handle: &str) -> Res<(i64, Profile)> {
    let handle = handle.to_ascii_lowercase();
    let row: ProfileRow = db
        .first(
            "SELECT u.id, u.handle, u.display_name, u.bio, u.status, u.created_at, u.follower_count, \
               u.following_count, u.post_count, u.show_following, u.picture, u.banner, u.like_count, u.rename_to, \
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
            following_hidden: row.show_following == 0 && row.id != me.id,
            picture: row.picture.filter(|_| show),
            banner: row.banner.filter(|_| show).and_then(|b| shown_banner(&me.storage, &b)),
            likes: row.like_count,
            rename_to: row.rename_to.filter(|_| me.is_admin),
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
        // Checked again inside the write, in case one of them just blocked the other.
        db.stmt(
            &format!(
                "INSERT OR IGNORE INTO follows (follower_id, followee_id) SELECT ?1, ?2 WHERE NOT {}",
                blocked("?2")
            ),
            &values,
        )?
    } else {
        db.stmt("DELETE FROM follows WHERE follower_id = ?1 AND followee_id = ?2", &values)?
    };
    let count = db.stmt("SELECT follower_count AS count FROM users WHERE id = ?1", &[V::I(id)])?;
    let results = me.commit(db, vec![change, count]).await?;
    if on {
        Live(env).look(me.id, id, &profile.handle).await;
        activity::tell(env, id).await;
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
    picture: Option<i64>,
}

fn user_page(mut rows: Vec<Listed>) -> Page<UserSummary> {
    let more = rows.len() > PAGE_SIZE;
    rows.truncate(PAGE_SIZE);
    let next = more.then(|| rows.last().map(|r| r.id)).flatten();
    Page {
        items: rows
            .into_iter()
            .map(|r| UserSummary { handle: r.handle, display_name: r.display_name, picture: r.picture })
            .collect(),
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
    let (own, other, shown) = match which {
        // Someone who hides whom they follow is missing from other people's
        // lists of followers too. The person they follow does see them.
        List::Followers => ("followee_id", "follower_id", "(u.show_following = 1 OR u.id = ?1 OR ?2 = ?1)"),
        List::Following if profile.following_hidden => {
            return Err(ApiError::new(403, "hidden", format!("@{} keeps this private.", profile.handle)));
        }
        List::Following => ("follower_id", "followee_id", "1"),
    };
    let sql = format!(
        "SELECT u.id, u.handle, u.display_name, u.picture FROM follows f JOIN users u ON u.id = f.{other} \
         WHERE f.{own} = ?2 AND f.{other} > ?3 AND u.status = 0 AND {shown} AND NOT {} ORDER BY f.{other} LIMIT {}",
        blocked("u.id"),
        PAGE_SIZE + 1
    );
    Ok(user_page(db.all(&sql, &[V::I(me.id), V::I(id), V::I(cursor.unwrap_or(0))]).await?))
}

pub async fn blocks(db: &Db, me: &Viewer, cursor: Option<i64>) -> Res<Page<UserSummary>> {
    let sql = format!(
        "SELECT u.id, u.handle, {SHOWN_NAME} AS display_name, NULL AS picture FROM blocks b JOIN users u ON u.id = b.blocked_id \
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
        "SELECT u.id, u.handle, u.display_name, u.picture FROM users u WHERE u.handle >= ?2 AND u.handle < ?2 || '~' \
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
            db.stmt("DELETE FROM stories WHERE author_id = ?1", &id())?,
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
            db.stmt("DELETE FROM pictures WHERE user_id = ?1", &id())?,
            db.stmt("DELETE FROM notify_tokens WHERE user_id = ?1", &id())?,
            db.stmt("DELETE FROM saved_stickers WHERE user_id = ?1", &id())?,
            db.stmt("DELETE FROM stickers WHERE maker_id = ?1", &id())?,
            db.stmt("UPDATE reports SET detail = '' WHERE reporter_id = ?1", &id())?,
            db.stmt(
                "INSERT OR IGNORE INTO retired_handles (handle_hash) VALUES (?1)",
                &[V::S(&handle_hash(env, &me.handle)?)],
            )?,
            db.stmt(
                "UPDATE users SET status = 2, is_admin = 0, handle = '~' || id, display_name = 'Deleted account', \
                 bio = '', picture = NULL, banner = NULL, rename_to = NULL, public_key = 'deleted:' || id, password_check = NULL, vault = NULL WHERE id = ?1",
                &id(),
            )?,
            db.stmt("DELETE FROM activity WHERE user_id = ?1", &id())?,
            db.stmt("UPDATE retired_handles SET user_id = NULL WHERE user_id = ?1", &id())?,
            db.stmt("DELETE FROM nonces WHERE user_id = ?1", &id())?,
        ],
    )
    .await?;
    Live(env).drop(me.id).await;
    Ok(())
}
