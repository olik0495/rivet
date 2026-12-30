//! Who is asking, and did they really sign this exact request?
use crate::{
    db::{Db, V},
    error::{ApiError, Res},
    storage::Storage,
};
use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{Aead, Payload},
};
use ed25519_dalek::{Signature, VerifyingKey};
use futures_util::TryStreamExt;
use hmac::{Hmac, KeyInit, Mac};
use rivet_types::{
    picture,
    signing::{self, HEADER_KEY, HEADER_NONCE, HEADER_SIGNATURE, HEADER_TIMESTAMP, NONCE_BYTES},
    sticker,
};
use serde::Deserialize;
use sha2::Sha256;
use std::{cell::RefCell, net::IpAddr};
use worker::{D1PreparedStatement, D1Result, Env, Request};

const CHALLENGE_SECONDS: i64 = 120;
const NONCE_KEEP_SECONDS: i64 = 86_400 + 2 * signing::MAX_CLOCK_SKEW;

pub fn now() -> i64 {
    (worker::Date::now().as_millis() / 1000) as i64
}

/// The parts of a request that are covered by its signature.
pub struct Incoming {
    pub method: String,
    pub host: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    path_and_query: String,
    pub body: Vec<u8>,
    /// The caller's address, or for IPv6 the part that identifies their network.
    pub network: String,
}

const MAX_BODY: usize = 8 * 1024;
/// Only profile pictures and stickers need more room.
const MAX_PICTURE_BODY: usize = picture::MAX_TEXT + 64;
const MAX_STICKER_BODY: usize = sticker::MAX_TEXT + 1024;

/// One IPv6 customer usually controls a whole /64, so that counts as one
/// address. Otherwise they could dodge every limit by switching addresses.
fn network(ip: &str) -> String {
    match ip.parse::<IpAddr>() {
        Ok(IpAddr::V6(v6)) => v6.segments()[..4].iter().map(|s| format!("{s:x}:")).collect(),
        _ => ip.to_owned(),
    }
}

/// Reads the body and stops as soon as it is too large, whatever length the
/// request claimed to have.
async fn read_body(req: &mut Request, max: usize) -> Res<Vec<u8>> {
    let too_large = || ApiError::new(413, "too_large", "That request is too large.");
    let declared = req.headers().get("content-length")?.and_then(|n| n.parse::<usize>().ok());
    if declared.is_some_and(|n| n > max) {
        return Err(too_large());
    }
    let mut body = Vec::new();
    if req.inner().body().is_none() {
        return Ok(body);
    }
    let mut stream = req.stream()?;
    while let Some(chunk) = stream.try_next().await? {
        if body.len() + chunk.len() > max {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

impl Incoming {
    pub async fn read(req: &mut Request) -> Res<Self> {
        let url = req.url()?;
        let host = match (url.host_str(), url.port()) {
            (Some(h), Some(p)) => format!("{h}:{p}"),
            (Some(h), None) => h.to_owned(),
            _ => return Err(ApiError::invalid("Missing host.")),
        };
        let method = req.method().to_string();
        let path = url.path().trim_matches('/').to_owned();
        let max = match path.as_str() {
            "v1/me/picture" => MAX_PICTURE_BODY,
            "v1/stickers" => MAX_STICKER_BODY,
            _ => MAX_BODY,
        };
        let body = if method == "GET" { Vec::new() } else { read_body(req, max).await? };
        let path_and_query = match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_owned(),
        };
        Ok(Self {
            method,
            host,
            path,
            query: url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect(),
            path_and_query,
            body,
            network: network(req.headers().get("cf-connecting-ip")?.as_deref().unwrap_or("local")),
        })
    }

    pub fn param(&self, name: &str) -> Option<&str> {
        self.query.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    pub fn cursor(&self) -> Res<Option<i64>> {
        match self.param("cursor") {
            None | Some("") => Ok(None),
            Some(c) => match c.parse::<i64>() {
                Ok(n) if (0..1 << 53).contains(&n) => Ok(Some(n)),
                _ => Err(ApiError::invalid("Invalid page cursor.")),
            },
        }
    }

    pub fn json<'a, T: Deserialize<'a>>(&'a self) -> Res<T> {
        serde_json::from_slice(&self.body).map_err(|_| ApiError::invalid("The request couldn't be read."))
    }
}

/// A checked signature, before looking up the account behind it.
pub struct Signed {
    pub public_key: String,
    timestamp: i64,
    nonce: String,
}

fn check(public_key: &str, message: &str, signature: &str) -> Res<()> {
    let bad = || ApiError::unauthorized("The signature isn't valid.");
    let key = signing::decode::<32>(public_key).ok_or_else(bad)?;
    let signature = signing::decode::<64>(signature).ok_or_else(bad)?;
    VerifyingKey::from_bytes(&key)
        .and_then(|k| k.verify_strict(message.as_bytes(), &Signature::from_bytes(&signature)))
        .map_err(|_| bad())
}

pub fn verify_request(req: &Request, incoming: &Incoming) -> Res<Signed> {
    let header =
        |name: &str| req.headers().get(name).ok().flatten().ok_or_else(|| ApiError::unauthorized("Please log in."));
    let public_key = header(HEADER_KEY)?;
    let nonce = header(HEADER_NONCE)?;
    let signature = header(HEADER_SIGNATURE)?;
    let timestamp: i64 = header(HEADER_TIMESTAMP)?.parse().map_err(|_| ApiError::unauthorized("Invalid timestamp."))?;
    if !signing::timestamp_is_fresh(timestamp, now()) {
        return Err(ApiError::new(401, "stale", "This request is too old. Check that your device's clock is right."));
    }
    if signing::decode::<NONCE_BYTES>(&nonce).is_none() {
        return Err(ApiError::unauthorized("Invalid request code."));
    }
    let message = signing::request_message(
        &incoming.method,
        &incoming.host,
        &incoming.path_and_query,
        &incoming.body,
        timestamp,
        &nonce,
    );
    check(&public_key, &message, &signature)?;
    Ok(Signed { public_key, timestamp, nonce })
}

#[derive(Deserialize)]
struct UserRow {
    id: i64,
    handle: String,
    is_admin: i64,
    status: i64,
    has_password: i64,
    show_online: i64,
    show_following: i64,
    picture: Option<i64>,
    rename_to: Option<String>,
}

/// The logged-in user. Every change they make goes through [`Viewer::commit`].
pub struct Viewer {
    pub id: i64,
    pub handle: String,
    pub is_admin: bool,
    pub suspended: bool,
    pub has_password: bool,
    pub show_online: bool,
    pub show_following: bool,
    pub picture: Option<i64>,
    pub rename_to: Option<String>,
    pub storage: Storage,
    code: RefCell<Option<(i64, String)>>,
}

impl Viewer {
    async fn load(env: &Env, db: &Db, public_key: &str) -> Res<Self> {
        let row: Option<UserRow> = db
            .first(
                "SELECT id, handle, is_admin, status, vault IS NOT NULL AS has_password, show_online, \
                 show_following, picture, rename_to \
                 FROM users WHERE public_key = ?1",
                &[V::S(public_key)],
            )
            .await?;
        let row = row.ok_or_else(|| ApiError::new(401, "no_account", "There's no account for this key."))?;
        Ok(Self {
            id: row.id,
            handle: row.handle,
            is_admin: row.is_admin == 1 && row.status == 0,
            suspended: row.status != 0,
            has_password: row.has_password == 1,
            show_online: row.show_online == 1,
            show_following: row.show_following == 1,
            picture: row.picture,
            rename_to: row.rename_to,
            storage: Storage::new(env),
            code: RefCell::new(None),
        })
    }

    pub async fn from_request(env: &Env, db: &Db, incoming: &Incoming, signed: Signed) -> Res<Self> {
        let viewer = Self::load(env, db, &signed.public_key).await?;
        if incoming.method != "GET" {
            let leaving = incoming.method == "DELETE" && incoming.path == "v1/me";
            if viewer.suspended && !leaving {
                return Err(ApiError::new(403, "suspended", "Your account is suspended."));
            }
            viewer.code.replace(Some((signed.timestamp, signed.nonce)));
        }
        Ok(viewer)
    }

    /// Runs a change in one transaction with its single-use code and the write
    /// limits. A replay or a user over the limit rolls the whole change back.
    pub async fn commit(&self, db: &Db, changes: Vec<D1PreparedStatement>) -> Res<Vec<D1Result>> {
        let (ts, nonce) = self.code.take().ok_or_else(|| ApiError::internal("commit called twice, or on a read"))?;
        let mut all = vec![
            db.stmt(
                "DELETE FROM nonces WHERE user_id = ?1 AND ts < ?2",
                &[V::I(self.id), V::I(now() - NONCE_KEEP_SECONDS)],
            )?,
            db.stmt(
                "INSERT INTO nonces (user_id, ts, nonce) VALUES (?1, ?2, ?3)",
                &[V::I(self.id), V::I(ts), V::S(&nonce)],
            )?,
        ];
        all.extend(changes);
        Ok(db.batch(all).await?.split_off(2))
    }

    /// A name nobody can predict, different for every request and every `n`.
    pub fn unguessable(&self, env: &Env, n: usize) -> Res<String> {
        let code = self.code.borrow();
        let (ts, nonce) = code.as_ref().ok_or_else(|| ApiError::internal("a name without a single-use code"))?;
        fingerprint(env, "upload", &format!("{}\n{ts}\n{nonce}\n{n}", self.id))
    }

    /// True when a change was requested but nothing was committed.
    pub fn has_unused_code(&self) -> bool {
        self.code.borrow().is_some()
    }

    pub fn require_admin(&self) -> Res<()> {
        if self.is_admin { Ok(()) } else { Err(ApiError::forbidden("Only moderators can do that.")) }
    }
}

fn mac(env: &Env, purpose: &str, message: &str) -> Res<Hmac<Sha256>> {
    let secret = env.secret("SERVER_SECRET").map_err(|_| ApiError::internal("SERVER_SECRET is not set"))?.to_string();
    if secret.len() < 32 {
        return Err(ApiError::internal("SERVER_SECRET must be at least 32 characters"));
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).map_err(|_| ApiError::internal("hmac key"))?;
    mac.update(format!("{purpose}\n{message}").as_bytes());
    Ok(mac)
}

/// A one-way fingerprint, so raw IP addresses never reach the database.
pub fn fingerprint(env: &Env, purpose: &str, message: &str) -> Res<String> {
    Ok(signing::encode(&mac(env, purpose, message)?.finalize().into_bytes()))
}

const SEALED: &str = "s1.";

/// Locks a value with the server's secret before it's stored, so that a copy
/// of the database alone is useless. The nonce is worked out from the content:
/// the same value gives the same result, and nothing else is learned from it.
fn seal_with(key: &[u8; 32], nonce: &[u8; 32], owner: &str, text: &str) -> Option<String> {
    let nonce: [u8; 24] = nonce[..24].try_into().ok()?;
    let cipher = XChaCha20Poly1305::new_from_slice(key).ok()?;
    let locked = cipher.encrypt(&nonce.into(), Payload { msg: text.as_bytes(), aad: owner.as_bytes() }).ok()?;
    Some(format!("{SEALED}{}", signing::encode(&[nonce.as_slice(), &locked].concat())))
}

fn open_with(key: &[u8; 32], owner: &str, stored: &str) -> Option<String> {
    let bytes = signing::decode_any(stored.strip_prefix(SEALED)?)?;
    let (nonce, locked) = bytes.split_at_checked(24)?;
    let nonce: [u8; 24] = nonce.try_into().ok()?;
    let cipher = XChaCha20Poly1305::new_from_slice(key).ok()?;
    String::from_utf8(cipher.decrypt(&nonce.into(), Payload { msg: locked, aad: owner.as_bytes() }).ok()?).ok()
}

pub fn seal(env: &Env, owner: &str, text: &str) -> Res<String> {
    let key = mac(env, "vault-key", "")?.finalize().into_bytes().into();
    let nonce = mac(env, "vault-nonce", &format!("{owner}\n{text}"))?.finalize().into_bytes().into();
    seal_with(&key, &nonce, owner, text).ok_or_else(|| ApiError::internal("seal"))
}

/// Values stored before v0.1.2 aren't sealed yet. The daily cleanup does that.
pub fn unseal(env: &Env, owner: &str, stored: String) -> Res<String> {
    if !stored.starts_with(SEALED) {
        return Ok(stored);
    }
    let key = mac(env, "vault-key", "")?.finalize().into_bytes().into();
    open_with(&key, owner, &stored).ok_or_else(|| ApiError::internal("unseal: was SERVER_SECRET changed?"))
}

/// Challenges are signed instead of stored, so asking for one costs no writes.
pub fn new_challenge(env: &Env, public_key: &str) -> Res<String> {
    if signing::decode::<32>(public_key).is_none() {
        return Err(ApiError::invalid("That isn't a valid public key."));
    }
    let expires = worker::Date::now().as_millis() as i64 + CHALLENGE_SECONDS * 1000;
    let tag = fingerprint(env, "challenge", &format!("{public_key}\n{expires}"))?;
    Ok(format!("{expires}.{tag}"))
}

pub async fn login(env: &Env, db: &Db, host: &str, login: &rivet_types::api::Login) -> Res<Viewer> {
    let bad = || ApiError::new(401, "bad_challenge", "The login expired. Please try again.");
    let (expires, tag) = login.challenge.split_once('.').ok_or_else(bad)?;
    let expires_ms: i64 = expires.parse().map_err(|_| bad())?;
    let tag = signing::decode::<32>(tag).ok_or_else(bad)?;
    mac(env, "challenge", &format!("{}\n{expires_ms}", login.public_key))?.verify_slice(&tag).map_err(|_| bad())?;
    if expires_ms / 1000 < now() {
        return Err(bad());
    }
    check(&login.public_key, &signing::login_message(host, &login.challenge), &login.signature)?;
    let viewer = Viewer::load(env, db, &login.public_key).await?;
    viewer.code.replace(Some((expires_ms / 1000, signing::encode(&tag))));
    viewer.commit(db, vec![]).await?;
    Ok(viewer)
}

/// Deletes used codes, and sign-up and login fingerprints that are no longer needed.
pub async fn forget_expired(db: &Db) -> Res<()> {
    db.batch(vec![
        db.stmt("DELETE FROM nonces WHERE ts < ?1", &[V::I(now() - NONCE_KEEP_SECONDS)])?,
        db.stmt("DELETE FROM signup_log WHERE day < ?1", &[V::I(now() / 86_400 - 1)])?,
        db.stmt("DELETE FROM login_log WHERE day < ?1", &[V::I(now() / 86_400 - 1)])?,
    ])
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{network, open_with, seal_with};

    #[test]
    fn sealed_values_need_the_secret_and_the_right_owner() {
        let (key, nonce) = ([1; 32], [2; 32]);
        let stored = seal_with(&key, &nonce, "ada", "locked key").unwrap_or_default();
        assert!(stored.starts_with("s1.") && !stored.contains("locked"));
        assert_eq!(open_with(&key, "ada", &stored).as_deref(), Some("locked key"));
        assert_eq!(open_with(&[3; 32], "ada", &stored), None);
        assert_eq!(open_with(&key, "bob", &stored), None);
        for bad in ["", "s1.", "s1.AAAA", "locked key"] {
            assert_eq!(open_with(&key, "ada", bad), None);
        }
    }

    #[test]
    fn one_ipv6_customer_counts_once() {
        assert_eq!(network("2001:db8:1:2::1"), network("2001:db8:1:2:ffff:1:2:3"));
        assert_ne!(network("2001:db8:1:2::1"), network("2001:db8:1:3::1"));
        assert_eq!(network("203.0.113.9"), "203.0.113.9");
    }
}
