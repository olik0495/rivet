//! Runs against a real Worker with a real local D1 database.
#![allow(clippy::unwrap_used)]
use rivet_client::{ApiClient, Keypair, Reply};
use rivet_types::api::*;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU32, Ordering};

fn api() -> ApiClient {
    let origin = std::env::var("RIVET_TEST_API").expect("run these with `npm run test:api`");
    ApiClient::new(&origin, true).unwrap()
}

struct User {
    api: ApiClient,
    key: Keypair,
    handle: String,
}

static NEXT: AtomicU32 = AtomicU32::new(0);

async fn user(name: &str) -> User {
    let handle = format!("{name}_{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let (api, key) = (api(), Keypair::generate().unwrap());
    let me: Me = api
        .call(
            &key,
            "POST",
            "/v1/signup",
            Some(&Signup { handle: handle.clone(), display_name: name.into(), password: None }),
        )
        .await
        .unwrap();
    assert_eq!(me.handle, handle);
    User { api, key, handle }
}

fn moderator() -> User {
    User { api: api(), key: Keypair::from_seed(&[3; 32]), handle: "mod_demo".into() }
}

impl User {
    async fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> T {
        self.api.get(&self.key, path).await.unwrap_or_else(|e| panic!("GET {path}: {e:?}"))
    }
    async fn send<T: serde::de::DeserializeOwned>(&self, method: &str, path: &str, body: Value) -> T {
        self.api.call(&self.key, method, path, Some(&body)).await.unwrap_or_else(|e| panic!("{method} {path}: {e:?}"))
    }
    async fn act<T: serde::de::DeserializeOwned>(&self, method: &str, path: &str) -> T {
        self.api.call(&self.key, method, path, None::<&()>).await.unwrap_or_else(|e| panic!("{method} {path}: {e:?}"))
    }
    /// The error code of a request that must fail.
    async fn fails(&self, method: &str, path: &str, body: Option<Value>) -> String {
        match self.api.call::<Value>(&self.key, method, path, body.as_ref()).await {
            Ok(v) => panic!("{method} {path} should have failed, got {v}"),
            Err(e) => e.code,
        }
    }
    async fn raw(&self, method: &str, path: &str, body: Option<Value>) -> Reply {
        let nonce = ApiClient::nonce().unwrap();
        let body = body.map(|b| b.to_string().into_bytes()).unwrap_or_default();
        self.api.send_raw(Some((&self.key, self.api.now(), &nonce)), method, path, body).await.unwrap()
    }
    async fn post(&self, body: &str) -> i64 {
        self.send::<FeedItem>("POST", "/v1/posts", json!({ "body": body })).await.post.unwrap().id
    }
    async fn view(&self, id: i64) -> Option<Post> {
        self.get::<Thread>(&format!("/v1/posts/{id}")).await.items.pop().unwrap().post
    }
}

fn code(reply: &Reply) -> String {
    reply.parse::<Value>().unwrap_err().code
}

fn cost(reply: &Reply) -> (u32, u32) {
    let n = |h: &str| reply.headers.get(h).unwrap().to_str().unwrap().parse().unwrap();
    (n("x-rows-read"), n("x-rows-written"))
}

#[tokio::test]
async fn login_needs_the_right_key() {
    let ada = user("ada").await;
    assert_eq!(ada.api.login(&ada.key).await.unwrap().handle, ada.handle);
    assert_eq!(ada.api.login(&Keypair::generate().unwrap()).await.unwrap_err().code, "no_account");

    // A login answer works once, and only for the key it was made for.
    let ask = json!({ "public_key": ada.key.public_key() }).to_string().into_bytes();
    let challenge: Challenge =
        ada.api.send_raw(None, "POST", "/v1/auth/challenge", ask).await.unwrap().parse().unwrap();
    let message = rivet_types::signing::login_message(ada.api.host(), &challenge.challenge);
    let answer = |key: &Keypair, public: String| {
        json!({ "public_key": public, "challenge": challenge.challenge, "signature": key.sign(&message) })
            .to_string()
            .into_bytes()
    };
    let thief = Keypair::generate().unwrap();
    let send = |body| ada.api.send_raw(None, "POST", "/v1/auth/login", body);
    assert_eq!(send(answer(&thief, ada.key.public_key())).await.unwrap().status, 401);
    assert_eq!(send(answer(&thief, thief.public_key())).await.unwrap().status, 401);
    assert_eq!(send(answer(&ada.key, ada.key.public_key())).await.unwrap().status, 200);
    assert_eq!(code(&send(answer(&ada.key, ada.key.public_key())).await.unwrap()), "replayed");
}

#[tokio::test]
async fn replayed_stale_and_altered_requests_are_rejected() {
    let ada = user("ada").await;
    let body = json!({ "body": "only once" }).to_string().into_bytes();
    let (now, nonce) = (ada.api.now(), ApiClient::nonce().unwrap());
    let send = |ts, nonce, path, body| {
        let (api, key) = (&ada.api, &ada.key);
        async move { api.send_raw(Some((key, ts, nonce)), "POST", path, body).await.unwrap() }
    };
    assert_eq!(send(now, &nonce, "/v1/posts", body.clone()).await.status, 200);
    assert_eq!(code(&send(now, &nonce, "/v1/posts", body.clone()).await), "replayed");
    let page: Page<FeedItem> = ada.get(&format!("/v1/users/{}/posts", ada.handle)).await;
    assert_eq!(page.items.len(), 1, "a replay must not post again");

    let other = ApiClient::nonce().unwrap();
    assert_eq!(code(&send(now - 120, &other, "/v1/posts", body.clone()).await), "stale");
    assert_eq!(code(&send(now + 120, &other, "/v1/posts", body.clone()).await), "stale");
    assert_eq!(code(&send(now, "short", "/v1/posts", body.clone()).await), "unauthorized");

    // Sign one request, then send another.
    use rivet_types::signing::{HEADER_KEY, HEADER_NONCE, HEADER_SIGNATURE, HEADER_TIMESTAMP, request_message};
    let signature = ada.key.sign(&request_message("POST", ada.api.host(), "/v1/posts", &body, now, &other));
    let origin = std::env::var("RIVET_TEST_API").unwrap();
    let http = reqwest_like(
        &origin,
        "/v1/posts",
        &[
            (HEADER_KEY, &ada.key.public_key()),
            (HEADER_TIMESTAMP, &now.to_string()),
            (HEADER_NONCE, &other),
            (HEADER_SIGNATURE, &signature),
        ],
        r#"{"body":"altered"}"#,
    );
    assert!(http.starts_with("HTTP/1.1 401"), "{http}");
    // No signature at all.
    let http = reqwest_like(&origin, "/v1/posts", &[], r#"{"body":"anonymous"}"#);
    assert!(http.starts_with("HTTP/1.1 401"), "{http}");
}

/// A body without a declared length must not be read without end.
#[tokio::test]
async fn oversized_requests_are_refused() {
    use std::io::{Read, Write};
    let origin = std::env::var("RIVET_TEST_API").unwrap();
    let declared = reqwest_like(&origin, "/v1/signup", &[], &"x".repeat(9000));
    assert!(declared.starts_with("HTTP/1.1 413"), "{declared}");
    let host = origin.trim_start_matches("http://");
    let mut stream = std::net::TcpStream::connect(host).unwrap();
    let chunk = format!("{:x}\r\n{}\r\n", 4000, "x".repeat(4000));
    let head =
        format!("POST /v1/signup HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n");
    stream.write_all(format!("{head}{chunk}{chunk}{chunk}0\r\n\r\n").as_bytes()).unwrap();
    let mut out = String::new();
    stream.read_to_string(&mut out).unwrap();
    assert!(out.starts_with("HTTP/1.1 413"), "{out}");
}

/// A bare HTTP request, for sending what the real client refuses to send.
fn reqwest_like(origin: &str, path: &str, headers: &[(&str, &str)], body: &str) -> String {
    use std::io::{Read, Write};
    let host = origin.trim_start_matches("http://");
    let mut stream = std::net::TcpStream::connect(host).unwrap();
    let extra: String = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
    write!(
        stream,
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{extra}Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut out = String::new();
    stream.read_to_string(&mut out).unwrap();
    out
}

#[tokio::test]
async fn signup_rules() {
    let ada = user("ada").await;
    let signup = |key: Keypair, handle: String| async move {
        api()
            .call::<Me>(&key, "POST", "/v1/signup", Some(&Signup { handle, display_name: "X".into(), password: None }))
            .await
    };
    let new = || Keypair::generate().unwrap();
    assert_eq!(signup(new(), ada.handle.to_uppercase()).await.unwrap_err().code, "handle_taken");
    assert_eq!(signup(ada.key.clone(), "someone_else".into()).await.unwrap_err().code, "key_in_use");
    for bad in ["ab", "admin", "has space", "ąę_x"] {
        assert_eq!(signup(new(), bad.into()).await.unwrap_err().code, "invalid");
    }
    // Names and posts nobody can see.
    let blank = json!({ "display_name": "\u{3164}\u{200B}", "bio": "" });
    assert_eq!(ada.fails("PUT", "/v1/me", Some(blank)).await, "invalid");
    assert_eq!(ada.fails("POST", "/v1/posts", Some(json!({ "body": "\u{200D}\u{2800}" }))).await, "invalid");
    let me: Me = ada.send("PUT", "/v1/me", json!({ "display_name": "  Ada  ", "bio": "<b>hi</b>" })).await;
    assert_eq!((me.display_name.as_str(), me.bio.as_str()), ("Ada", "<b>hi</b>"));
}

async fn with_password(handle: &str, password: &str) -> Result<(Keypair, Me), rivet_client::ClientError> {
    let key = Keypair::generate().unwrap();
    let lock = rivet_client::derive(handle, password).await?.lock(&key)?;
    let new = Signup { handle: handle.into(), display_name: String::new(), password: Some(lock) };
    let me = api().call(&key, "POST", "/v1/signup", Some(&new)).await?;
    Ok((key, me))
}

#[tokio::test]
async fn username_and_password_open_the_account() {
    let (key, me) = with_password("Pat_Login", "correct horse").await.unwrap();
    assert_eq!((me.handle.as_str(), me.display_name.as_str(), me.has_password), ("pat_login", "Pat_Login", true));
    let api = api();
    let found = api.key_from_password("@PAT_login", "correct horse").await.unwrap();
    assert_eq!(found.public_key(), key.public_key());
    assert!(api.login(&found).await.unwrap().has_password);
    // A wrong password and an unknown name look the same.
    for (name, password) in [("pat_login", "wrong horse"), ("nobody_here", "correct horse"), ("!", "x")] {
        assert_eq!(api.key_from_password(name, password).await.unwrap_err().code, "wrong_password");
    }

    // A new password replaces the old one.
    let lock = rivet_client::derive("pat_login", "battery staple").await.unwrap().lock(&key).unwrap();
    let _: Done = api.call(&key, "PUT", "/v1/me/password", Some(&lock)).await.unwrap();
    assert_eq!(api.key_from_password("pat_login", "correct horse").await.unwrap_err().code, "wrong_password");
    assert_eq!(api.key_from_password("pat_login", "battery staple").await.unwrap().public_key(), key.public_key());

    // Deleting the account takes the password with it.
    let _: Done = api.call(&key, "DELETE", "/v1/me", Some(&json!({ "confirm_handle": "pat_login" }))).await.unwrap();
    assert_eq!(api.key_from_password("pat_login", "battery staple").await.unwrap_err().code, "wrong_password");
}

#[tokio::test]
async fn accounts_from_the_first_version_can_add_a_password() {
    let old = user("old").await;
    assert!(!old.get::<Me>("/v1/me").await.has_password);
    assert_eq!(old.api.key_from_password(&old.handle, "whatever 1").await.unwrap_err().code, "no_password");
    let lock = rivet_client::derive(&old.handle, "correct horse").await.unwrap().lock(&old.key).unwrap();
    for (check, vault) in [("short", lock.vault.as_str()), (lock.check.as_str(), "short"), ("", "")] {
        let bad = json!({ "check": check, "vault": vault });
        assert_eq!(old.fails("PUT", "/v1/me/password", Some(bad)).await, "invalid");
    }
    let _: Done = old.api.call(&old.key, "PUT", "/v1/me/password", Some(&lock)).await.unwrap();
    assert!(old.get::<Me>("/v1/me").await.has_password);
    let found = old.api.key_from_password(&old.handle, "correct horse").await.unwrap();
    assert_eq!(found.public_key(), old.key.public_key());
}

#[tokio::test]
async fn password_guessing_is_limited() {
    let (key, _) = with_password("guess_me", "correct horse").await.unwrap();
    let check = rivet_client::derive("guess_me", "wrong horse").await.unwrap().check;
    let api = api();
    let ask = json!({ "username": "guess_me", "check": check }).to_string().into_bytes();
    let mut codes = Vec::new();
    for _ in 0..8 {
        codes.push(code(&api.send_raw(None, "POST", "/v1/auth/password", ask.clone()).await.unwrap()));
    }
    assert_eq!(codes[..6], vec!["wrong_password"; 6]);
    assert_eq!(codes[6..], vec!["login_limited"; 2]);
    // Even the right password has to wait, but a logged-in device doesn't.
    assert_eq!(api.key_from_password("guess_me", "correct horse").await.unwrap_err().code, "login_limited");
    assert_eq!(api.login(&key).await.unwrap().handle, "guess_me");
}

#[tokio::test]
async fn posts_replies_and_validation() {
    let (ada, bob) = (user("ada").await, user("bob").await);
    let id = ada.post("hello '); DROP TABLE posts; --").await;
    let reply: FeedItem = bob.send("POST", "/v1/posts", json!({ "body": "hi!", "reply_to": id })).await;
    let reply = reply.post.unwrap();
    assert_eq!(reply.reply_to, Some(id));
    assert_eq!(ada.view(id).await.unwrap().replies, 1);
    let page: Page<FeedItem> = ada.get(&format!("/v1/posts/{id}/replies")).await;
    assert_eq!(page.items.len(), 1);
    let thread: Thread = ada.get(&format!("/v1/posts/{}", reply.id)).await;
    assert_eq!(thread.items.iter().map(|i| i.item_id).collect::<Vec<_>>(), [id, reply.id]);

    let long = "ż".repeat(301);
    for bad in [
        json!({ "body": "" }),
        json!({ "body": "  \n " }),
        json!({ "body": long }),
        json!({ "body": 5 }),
        json!({ "body": "x", "admin": true }),
        json!({ "body": "x", "reply_to": id, "quote_of": id }),
        json!({ "media_url": "https://www.tiktok.com/@a/video/1" }),
        json!({ "media_url": "http://a.example/v.mp4" }),
        json!({ "media_url": "https://a.example/v.mp4", "reply_to": id }),
    ] {
        assert_eq!(ada.fails("POST", "/v1/posts", Some(bad.clone())).await, "invalid", "{bad}");
    }
    assert_eq!(
        ada.fails("POST", "/v1/posts", Some(json!({ "body": "x", "reply_to": 999_999_999 }))).await,
        "unavailable"
    );
    let huge = ada.raw("POST", "/v1/posts", Some(json!({ "body": "x".repeat(20_000) }))).await;
    assert_eq!(huge.status, 413);
}

#[tokio::test]
async fn duplicate_likes_reposts_and_follows_count_once() {
    let (ada, bob) = (user("ada").await, user("bob").await);
    let id = ada.post("count me").await;
    for what in ["like", "repost"] {
        let path = format!("/v1/posts/{id}/{what}");
        assert_eq!(bob.act::<Toggled>("PUT", &path).await.count, 1);
        assert_eq!(bob.act::<Toggled>("PUT", &path).await.count, 1, "second {what} must not count");
        assert_eq!(ada.act::<Toggled>("PUT", &path).await.count, 2);
        assert_eq!(bob.act::<Toggled>("DELETE", &path).await.count, 1);
        assert_eq!(bob.act::<Toggled>("DELETE", &path).await.count, 1, "second undo must not count");
        assert_eq!(bob.act::<Toggled>("PUT", &path).await.count, 2);
    }
    // Ten at once still count once.
    let carl = user("carl").await;
    let path = format!("/v1/posts/{id}/like");
    let (a, b, c, d) = tokio::join!(
        carl.raw("PUT", &path, None),
        carl.raw("PUT", &path, None),
        carl.raw("PUT", &path, None),
        carl.raw("PUT", &path, None)
    );
    assert!([a, b, c, d].iter().all(|r| r.status == 200));
    let post = bob.view(id).await.unwrap();
    assert_eq!((post.likes, post.reposts, post.liked, post.reposted), (3, 2, true, true));

    let follow = format!("/v1/users/{}/follow", ada.handle);
    assert_eq!(bob.act::<Toggled>("PUT", &follow).await.count, 1);
    assert_eq!(bob.act::<Toggled>("PUT", &follow).await.count, 1);
    assert_eq!(bob.get::<Profile>(&format!("/v1/users/{}", bob.handle)).await.following, 1);
    assert_eq!(bob.act::<Toggled>("DELETE", &follow).await.count, 0);
    assert_eq!(ada.fails("PUT", &follow, None).await, "invalid", "can't follow yourself");
}

#[tokio::test]
async fn home_feed_shows_follows_and_reposts() {
    let (ada, bob, carl) = (user("ada").await, user("bob").await, user("carl").await);
    let _: Toggled = ada.act("PUT", &format!("/v1/users/{}/follow", bob.handle)).await;
    let from_bob = bob.post("from bob").await;
    let from_carl = carl.post("from carl").await;
    bob.send::<FeedItem>("POST", "/v1/posts", json!({ "body": "a reply", "reply_to": from_carl })).await;
    let ids = |p: &Page<FeedItem>| p.items.iter().filter_map(|i| i.post.as_ref().map(|p| p.id)).collect::<Vec<_>>();
    let home: Page<FeedItem> = ada.get("/v1/feed/home").await;
    assert_eq!(ids(&home), [from_bob], "strangers and replies stay out");

    let _: Toggled = bob.act("PUT", &format!("/v1/posts/{from_carl}/repost")).await;
    let home: Page<FeedItem> = ada.get("/v1/feed/home").await;
    assert_eq!(ids(&home), [from_carl, from_bob]);
    assert_eq!(home.items[0].reposted_by.as_ref().unwrap().handle, bob.handle);

    // Deleting the original leaves an "unavailable" repost behind.
    let _: Done = carl.act("DELETE", &format!("/v1/posts/{from_carl}")).await;
    let home: Page<FeedItem> = ada.get("/v1/feed/home").await;
    assert!(home.items[0].post.is_none() && home.items[0].reposted_by.is_some());
    let _: Toggled = bob.act("DELETE", &format!("/v1/posts/{from_carl}/repost")).await;
    assert_eq!(ada.get::<Page<FeedItem>>("/v1/feed/home").await.items.len(), 1);
}

#[tokio::test]
async fn quotes_embed_the_original_until_it_is_deleted() {
    let (ada, bob) = (user("ada").await, user("bob").await);
    let clip: FeedItem = ada
        .send(
            "POST",
            "/v1/posts",
            json!({ "body": "a clip", "media_url": "https://media.example.org/v.mp4", "credit": "Someone, CC BY 4.0" }),
        )
        .await;
    let clip = clip.post.unwrap();
    assert_eq!(clip.media.as_ref().unwrap().credit.as_deref(), Some("Someone, CC BY 4.0"));
    let quote: FeedItem = bob.send("POST", "/v1/posts", json!({ "body": "look", "quote_of": clip.id })).await;
    let quote = quote.post.unwrap();
    let embedded = quote.quoted.unwrap().post.unwrap();
    assert_eq!((embedded.id, embedded.media.unwrap().url.as_str()), (clip.id, "https://media.example.org/v.mp4"));
    assert_eq!(ada.view(clip.id).await.unwrap().quotes, 1);
    // Reposting a clip works just like reposting text.
    assert_eq!(bob.act::<Toggled>("PUT", &format!("/v1/posts/{}/repost", clip.id)).await.count, 1);

    let _: Done = ada.act("DELETE", &format!("/v1/posts/{}", clip.id)).await;
    assert!(bob.view(quote.id).await.unwrap().quoted.unwrap().post.is_none());
    assert!(bob.view(clip.id).await.is_none());
    for action in ["like", "repost"] {
        assert_eq!(bob.fails("PUT", &format!("/v1/posts/{}/{action}", clip.id), None).await, "unavailable");
    }
}

#[tokio::test]
async fn only_the_author_can_delete() {
    let (ada, bob) = (user("ada").await, user("bob").await);
    let id = ada.post("mine zebrafish").await;
    assert_eq!(bob.fails("DELETE", &format!("/v1/posts/{id}"), None).await, "not_found");
    assert!(ada.view(id).await.is_some());
    let found: Page<FeedItem> = bob.get("/v1/search/posts?q=zebrafish").await;
    assert_eq!(found.items.len(), 1);
    let _: Done = ada.act("DELETE", &format!("/v1/posts/{id}")).await;
    assert_eq!(ada.fails("DELETE", &format!("/v1/posts/{id}"), None).await, "not_found");
    assert_eq!(bob.get::<Page<FeedItem>>("/v1/search/posts?q=zebrafish").await.items.len(), 0);
    assert_eq!(ada.get::<Profile>(&format!("/v1/users/{}", ada.handle)).await.posts, 0);
}

#[tokio::test]
async fn pagination_visits_everything_once() {
    let ada = user("ada").await;
    let mut expected = Vec::new();
    for n in 0..PAGE_SIZE + 5 {
        expected.push(ada.post(&format!("post {n}")).await);
    }
    expected.reverse();
    for path in [format!("/v1/users/{}/posts?tab=posts", ada.handle), "/v1/feed/home?".into()] {
        let mut seen = Vec::new();
        let mut cursor = String::new();
        loop {
            let page: Page<FeedItem> = ada.get(&format!("{path}{cursor}")).await;
            assert!(page.items.len() <= PAGE_SIZE);
            seen.extend(page.items.iter().map(|i| i.item_id));
            // Something new arriving must not shift the next page.
            if cursor.is_empty() && path.contains("tab") {
                let late = ada.post("late arrival").await;
                let _: Done = ada.act("DELETE", &format!("/v1/posts/{late}")).await;
            }
            match page.next {
                Some(n) => cursor = format!("&cursor={n}"),
                None => break,
            }
        }
        assert_eq!(seen, expected, "{path}");
    }
    assert_eq!(ada.fails("GET", "/v1/feed/home?cursor=abc", None).await, "invalid");
    assert_eq!(ada.fails("GET", "/v1/feed/home?cursor=-5", None).await, "invalid");
    let popular: Page<FeedItem> = ada.get("/v1/feed/popular").await;
    let next: Page<FeedItem> = ada.get(&format!("/v1/feed/popular?cursor={}", popular.next.unwrap())).await;
    assert!(!next.items.is_empty() && next.items.iter().all(|n| popular.items.iter().all(|p| p.item_id != n.item_id)));
}

#[tokio::test]
async fn blocking_works_both_ways() {
    let (ada, bob) = (user("ada").await, user("bob").await);
    let _: Toggled = bob.act("PUT", &format!("/v1/users/{}/follow", ada.handle)).await;
    let id = ada.post("quokka sighting").await;
    let quote: FeedItem = bob.send("POST", "/v1/posts", json!({ "body": "wow", "quote_of": id })).await;
    let _: Toggled = ada.act("PUT", &format!("/v1/users/{}/block", bob.handle)).await;

    let seen: Profile = bob.get(&format!("/v1/users/{}", ada.handle)).await;
    assert!(seen.blocks_viewer && !seen.viewer_follows && seen.followers == 0);
    assert!(bob.view(id).await.is_none());
    assert!(ada.view(quote.item_id).await.is_none());
    assert!(bob.get::<Page<FeedItem>>("/v1/search/posts?q=quokka").await.items.is_empty());
    assert!(bob.get::<Page<FeedItem>>(&format!("/v1/users/{}/posts", ada.handle)).await.items.is_empty());
    assert!(bob.get::<Page<FeedItem>>("/v1/feed/home").await.items.iter().all(|i| i.item_id != id));
    for (method, path, body) in [
        ("PUT", format!("/v1/users/{}/follow", ada.handle), None),
        ("PUT", format!("/v1/posts/{id}/like"), None),
        ("PUT", format!("/v1/posts/{id}/repost"), None),
        ("POST", "/v1/posts".into(), Some(json!({ "body": "hey", "reply_to": id }))),
        ("POST", "/v1/posts".into(), Some(json!({ "body": "hey", "quote_of": id }))),
    ] {
        assert!(["forbidden", "unavailable"].contains(&bob.fails(method, &path, body).await.as_str()), "{path}");
    }
    let blocks: Page<UserSummary> = ada.get("/v1/blocks").await;
    assert_eq!(blocks.items[0].handle, bob.handle);
    let _: Toggled = ada.act("DELETE", &format!("/v1/users/{}/block", bob.handle)).await;
    assert!(bob.view(id).await.is_some());
}

#[tokio::test]
async fn moderation() {
    let (ada, bob, moderator) = (user("ada").await, user("bob").await, moderator());
    let id = bob.post("something nasty").await;
    let report = json!({ "post_id": id, "reason": "spam", "detail": "look" });
    let _: Done = ada.send("POST", "/v1/reports", report.clone()).await;
    let _: Done = ada.send("POST", "/v1/reports", report).await;
    let _: Done = ada.send("POST", "/v1/reports", json!({ "handle": bob.handle, "reason": "harassment" })).await;
    assert_eq!(ada.fails("POST", "/v1/reports", Some(json!({ "reason": "spam" }))).await, "invalid");
    assert_eq!(bob.fails("POST", "/v1/reports", Some(json!({ "post_id": id, "reason": "spam" }))).await, "invalid");

    // Ordinary users can't reach any moderator tool.
    for (method, path, body) in [
        ("GET", "/v1/admin/reports".to_owned(), None),
        ("POST", "/v1/admin/reports/1".into(), Some(json!({ "action": "dismiss" }))),
        ("DELETE", format!("/v1/admin/posts/{id}"), None),
        ("PUT", format!("/v1/admin/users/{}/suspended", bob.handle), None),
    ] {
        assert_eq!(ada.fails(method, &path, body).await, "forbidden", "{path}");
    }
    let open: Page<Report> = moderator.get("/v1/admin/reports").await;
    let mine: Vec<&Report> = open.items.iter().filter(|r| r.subject == bob.handle).collect();
    assert_eq!(mine.len(), 2, "a repeated report is stored once");
    let about_post = mine.iter().find(|r| r.post_id == Some(id)).unwrap();
    assert_eq!(about_post.post_body.as_deref(), Some("something nasty"));
    let about_user = mine.iter().find(|r| r.post_id.is_none()).unwrap();
    let act = |report: i64, action: &'static str| {
        let m = &moderator;
        async move { m.send::<Done>("POST", &format!("/v1/admin/reports/{report}"), json!({ "action": action })).await }
    };
    act(about_post.id, "remove_post").await;
    assert!(ada.view(id).await.is_none());

    let second = bob.post("still here").await;
    act(about_user.id, "suspend_user").await;
    assert_eq!(bob.fails("POST", "/v1/posts", Some(json!({ "body": "let me in" }))).await, "suspended");
    let hidden: Profile = ada.get(&format!("/v1/users/{}", bob.handle)).await;
    assert_eq!((hidden.display_name.as_str(), hidden.bio.as_str()), ("Suspended account", ""));
    assert!(ada.view(second).await.is_none());
    let _: Done = moderator.act("DELETE", &format!("/v1/admin/users/{}/suspended", bob.handle)).await;
    assert!(ada.view(second).await.is_some());
    let _: Done = moderator.act("DELETE", &format!("/v1/admin/posts/{second}")).await;
    assert!(ada.view(second).await.is_none());
    let left: Page<Report> = moderator.get("/v1/admin/reports").await;
    assert!(left.items.iter().all(|r| r.subject != bob.handle));
}

#[tokio::test]
async fn deleting_an_account_erases_it() {
    let (ada, bob) = (user("ada").await, user("bob").await);
    let theirs = bob.post("bob's post").await;
    let mine = ada.post("ada's axolotl").await;
    let _: Toggled = ada.act("PUT", &format!("/v1/posts/{theirs}/like")).await;
    let _: Toggled = ada.act("PUT", &format!("/v1/posts/{theirs}/repost")).await;
    let _: Toggled = ada.act("PUT", &format!("/v1/users/{}/follow", bob.handle)).await;
    ada.send::<FeedItem>("POST", "/v1/posts", json!({ "body": "bye", "reply_to": theirs })).await;
    assert_eq!(ada.fails("DELETE", "/v1/me", Some(json!({ "confirm_handle": "wrong" }))).await, "invalid");
    let _: Done = ada.send("DELETE", "/v1/me", json!({ "confirm_handle": ada.handle })).await;

    assert_eq!(ada.api.login(&ada.key).await.unwrap_err().code, "no_account");
    assert_eq!(bob.fails("GET", &format!("/v1/users/{}", ada.handle), None).await, "not_found");
    assert!(bob.view(mine).await.is_none());
    assert!(bob.get::<Page<FeedItem>>("/v1/search/posts?q=axolotl").await.items.is_empty());
    let post = bob.view(theirs).await.unwrap();
    assert_eq!((post.likes, post.reposts, post.replies), (0, 0, 0));
    assert_eq!(bob.get::<Profile>(&format!("/v1/users/{}", bob.handle)).await.followers, 0);
    // Nobody can take over the old handle, but the person may start again.
    let again = |handle: String| {
        let ada = &ada;
        async move {
            ada.api
                .call::<Me>(
                    &ada.key,
                    "POST",
                    "/v1/signup",
                    Some(&Signup { handle, display_name: "A".into(), password: None }),
                )
                .await
        }
    };
    assert_eq!(again(ada.handle.clone()).await.unwrap_err().code, "handle_taken");
    assert!(again(format!("{}x", ada.handle)).await.is_ok());
}

#[tokio::test]
async fn write_limit_stops_floods() {
    let ada = user("ada").await;
    let mut accepted = 0;
    let code = loop {
        let reply = ada.raw("PUT", "/v1/me", Some(json!({ "display_name": format!("n{accepted}"), "bio": "" }))).await;
        if reply.status != 200 {
            break code(&reply);
        }
        accepted += 1;
        assert!(accepted <= 40, "the limit never triggered");
    };
    assert_eq!((code.as_str(), accepted), ("rate_limited", 40));
    assert_eq!(ada.get::<Me>("/v1/me").await.display_name, "n39", "the refused change was rolled back");
}

#[tokio::test]
async fn search_users_by_handle() {
    let zed = user("zedekiah").await;
    let found: Page<UserSummary> = zed.get("/v1/search/users?q=%40ZEDEK").await;
    assert!(found.items.iter().any(|u| u.handle == zed.handle));
    assert!(zed.get::<Page<UserSummary>>("/v1/search/users?q=%25").await.items.is_empty());
    assert!(zed.get::<Page<FeedItem>>("/v1/search/posts?q=%22%20OR").await.next.is_none());
}

/// Guards the free tier: these ceilings only move on purpose.
#[tokio::test]
async fn costs_stay_within_budget() {
    let (ada, bob) = (user("ada").await, user("bob").await);
    let _: Toggled = ada.act("PUT", &format!("/v1/users/{}/follow", bob.handle)).await;
    for n in 0..22 {
        bob.post(&format!("budget {n}")).await;
    }
    let posted = ada.raw("POST", "/v1/posts", Some(json!({ "body": "how much does this cost" }))).await;
    let id = posted.parse::<FeedItem>().unwrap().item_id;
    let mut report = vec![("post", cost(&posted), 60, 14)];
    report.push(("like", cost(&bob.raw("PUT", &format!("/v1/posts/{id}/like"), None).await), 60, 4));
    report.push(("repost", cost(&bob.raw("PUT", &format!("/v1/posts/{id}/repost"), None).await), 60, 7));
    report.push(("follow", cost(&bob.raw("PUT", &format!("/v1/users/{}/follow", ada.handle), None).await), 60, 6));
    report.push(("home", cost(&ada.raw("GET", "/v1/feed/home", None).await), 700, 0));
    report.push(("recent", cost(&ada.raw("GET", "/v1/feed/recent", None).await), 400, 0));
    report.push(("clips", cost(&ada.raw("GET", "/v1/feed/clips", None).await), 400, 0));
    report.push(("search", cost(&ada.raw("GET", "/v1/search/posts?q=budget", None).await), 500, 0));
    for (name, (read, written), max_read, max_written) in &report {
        println!("COST {name}: {read} rows read, {written} rows written");
        assert!(read <= max_read && written <= max_written, "{name} costs {read} reads, {written} writes");
    }
}
