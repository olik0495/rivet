//! Runs against a real Worker with a real local D1 database.
#![allow(clippy::unwrap_used)]
use rivet_client::{ApiClient, Keypair, Live, Reply, chat, sticker::Sticker, upload::File};
use rivet_types::{api::*, sticker, upload::FileKind};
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

async fn befriend(a: &User, b: &User) {
    let _: Toggled = a.act("PUT", &format!("/v1/users/{}/follow", b.handle)).await;
    let _: Toggled = b.act("PUT", &format!("/v1/users/{}/follow", a.handle)).await;
}

/// The next event of one kind. Others, like someone coming online, are skipped.
async fn event(live: &mut Live, kind: &str) -> Value {
    let wait = async {
        loop {
            let text = live.next().await.expect("the connection closed");
            let event: Value = serde_json::from_str(&text).unwrap_or_default(); // "pong" isn't JSON
            if event["type"] == kind {
                return event;
            }
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), wait).await.unwrap_or_else(|_| panic!("no {kind} event"))
}

impl User {
    async fn write_to(&self, to: &User, text: &str) -> Message {
        let body = chat::seal(&self.key, &to.key.public_key(), text).unwrap();
        self.send("POST", &format!("/v1/chats/{}", to.handle), json!({ "body": body })).await
    }
    async fn talk_with(&self, other: &User) -> Conversation {
        self.get(&format!("/v1/chats/{}", other.handle)).await
    }
    async fn read_up_to(&self, other: &User, last: i64) {
        let _: Done = self.send("PUT", &format!("/v1/chats/{}/read", other.handle), json!({ "last": last })).await;
    }
    async fn make_sticker(&self, shade: u8) -> Sticker {
        let (made, data) = Sticker::make(&sticker::sample(shade)).unwrap();
        let _: Done = self
            .send("POST", "/v1/stickers", json!({ "data": data, "body": made.seal_for_me(&self.key).unwrap() }))
            .await;
        made
    }
    async fn stickers(&self) -> Vec<Sticker> {
        let saved: Page<SavedSticker> = self.get("/v1/stickers").await;
        saved.items.iter().map(|s| Sticker::from_collection(&self.key, &s.body).unwrap()).collect()
    }
    async fn chats(&self) -> Vec<Chat> {
        self.get::<Page<Chat>>("/v1/chats").await.items
    }
    async fn live(&self) -> Live {
        self.api.live(&self.key).await.unwrap()
    }
}

#[tokio::test]
async fn only_mutual_followers_can_chat() {
    let (ada, bob, eve) = (user("ada").await, user("bob").await, user("eve").await);
    let to_bob = format!("/v1/chats/{}", bob.handle);
    let body = || Some(json!({ "body": chat::seal(&ada.key, &bob.key.public_key(), "hi").unwrap() }));
    assert_eq!(ada.fails("POST", &to_bob, body()).await, "not_friends");
    let _: Toggled = ada.act("PUT", &format!("/v1/users/{}/follow", bob.handle)).await;
    assert_eq!(ada.fails("POST", &to_bob, body()).await, "not_friends", "following one way isn't enough");
    assert!(ada.get::<Page<UserSummary>>("/v1/friends").await.items.is_empty());
    let _: Toggled = bob.act("PUT", &format!("/v1/users/{}/follow", ada.handle)).await;
    assert_eq!(ada.get::<Page<UserSummary>>("/v1/friends").await.items[0].handle, bob.handle);

    let first = ada.write_to(&bob, "hello bob").await;
    ada.write_to(&bob, "are you there?").await;
    let list = bob.chats().await;
    assert_eq!((list.len(), list[0].unread, list[0].can_chat), (1, 2, true));
    assert_eq!(list[0].user.handle, ada.handle);
    let talk: Conversation = bob.get(&format!("/v1/chats/{}", ada.handle)).await;
    let texts: Vec<_> =
        talk.items.iter().map(|m| chat::open(&bob.key, &talk.public_key, false, &m.body).unwrap()).collect();
    assert_eq!(texts, ["are you there?", "hello bob"]);
    assert!(!talk.items[0].body.contains("there"));

    // Reading, and what a stranger sees.
    let read = |last: i64| json!({ "last": last });
    let _: Done = bob.send("PUT", &format!("/v1/chats/{}/read", ada.handle), read(first.id)).await;
    assert_eq!(bob.chats().await[0].unread, 2, "a newer message is still unread");
    let _: Done = bob.send("PUT", &format!("/v1/chats/{}/read", ada.handle), read(talk.items[0].id)).await;
    assert_eq!(bob.chats().await[0].unread, 0);
    assert!(eve.chats().await.is_empty());
    assert!(eve.get::<Conversation>(&to_bob).await.items.is_empty());
    assert_eq!(eve.fails("DELETE", &format!("/v1/messages/{}", first.id), None).await, "not_found");
    assert_eq!(bob.fails("DELETE", &format!("/v1/messages/{}", first.id), None).await, "not_found");
    for bad in ["hello", "", &"A".repeat(6100)] {
        assert_eq!(ada.fails("POST", &to_bob, Some(json!({ "body": bad }))).await, "invalid");
    }

    // Taking back the newest message shows the one before it.
    let _: Done = ada.act("DELETE", &format!("/v1/messages/{}", talk.items[0].id)).await;
    assert_eq!(bob.chats().await[0].last.as_ref().map(|m| m.id), Some(first.id));

    // Taking back an unread message lowers the count, a read one doesn't.
    let third = ada.write_to(&bob, "one").await;
    let fourth = ada.write_to(&bob, "two").await;
    assert!(third.id > talk.items[0].id, "ids are never used twice");
    let _: Done = ada.act("DELETE", &format!("/v1/messages/{}", fourth.id)).await;
    assert_eq!(bob.chats().await[0].unread, 1);
    let extra = ada.write_to(&bob, "three").await;
    let _: Done = bob.send("PUT", &format!("/v1/chats/{}/read", ada.handle), read(extra.id)).await;
    ada.write_to(&bob, "four").await;
    let _: Done = ada.act("DELETE", &format!("/v1/messages/{}", extra.id)).await;
    let _: Done = ada.act("DELETE", &format!("/v1/messages/{}", third.id)).await;
    assert_eq!(bob.chats().await[0].unread, 1);

    // Unfollowing ends the chat but keeps what was said. Blocking hides it.
    let _: Toggled = bob.act("DELETE", &format!("/v1/users/{}/follow", ada.handle)).await;
    assert_eq!(ada.fails("POST", &to_bob, body()).await, "not_friends");
    let kept: Conversation = ada.get(&to_bob).await;
    assert_eq!((kept.items.len(), kept.can_chat), (2, false));
    let _: Toggled = bob.act("PUT", &format!("/v1/users/{}/block", ada.handle)).await;
    assert!(ada.chats().await.is_empty() && bob.chats().await.is_empty());
    assert_eq!(ada.fails("GET", &to_bob, None).await, "not_found");
}

#[tokio::test]
async fn a_long_chat_comes_in_pages_and_goes_with_the_account() {
    let (ada, bob) = (user("ada").await, user("bob").await);
    befriend(&ada, &bob).await;
    for n in 0..45 {
        let (from, to) = if n % 3 == 0 { (&ada, &bob) } else { (&bob, &ada) };
        from.write_to(to, &format!("message {n}")).await;
    }
    let path = format!("/v1/chats/{}", bob.handle);
    let first: Conversation = ada.get(&path).await;
    assert_eq!(first.items.len(), 40);
    let second: Conversation = ada.get(&format!("{path}?cursor={}", first.next.unwrap())).await;
    assert_eq!((second.items.len(), second.next), (5, None));
    let ids: std::collections::BTreeSet<i64> = first.items.iter().chain(&second.items).map(|m| m.id).collect();
    assert_eq!(ids.len(), 45);

    let _: Done = bob.send("DELETE", "/v1/me", json!({ "confirm_handle": bob.handle })).await;
    assert!(ada.chats().await.is_empty());
    for m in &first.items {
        if m.from == ada.handle {
            assert_eq!(ada.fails("DELETE", &format!("/v1/messages/{}", m.id), None).await, "not_found");
            break;
        }
    }
}

#[tokio::test]
async fn messages_and_typing_arrive_live() {
    let (ada, bob, eve) = (user("ada").await, user("bob").await, user("eve").await);
    befriend(&ada, &bob).await;
    assert_eq!(code(&ada.raw("GET", "/v1/live", None).await), "upgrade");
    assert_eq!(ada.api.live(&Keypair::generate().unwrap()).await.err().unwrap().code, "no_account");
    let (mut a, mut b, mut other) = (ada.live().await, bob.live().await, eve.live().await);
    assert!(a.say("ping").await);
    assert_eq!(event(&mut b, "hello").await["online"], json!([ada.handle]));

    assert!(a.say(&json!({ "typing": bob.handle }).to_string()).await);
    assert_eq!(event(&mut b, "typing").await["handle"], json!(ada.handle));
    let sent = ada.write_to(&bob, "psst").await;
    let got = event(&mut b, "message").await;
    assert_eq!(got["message"]["id"], json!(sent.id));
    assert_eq!(got["user"]["handle"], json!(ada.handle));
    let (key, body) = (got["public_key"].as_str().unwrap(), got["message"]["body"].as_str().unwrap());
    assert_eq!(chat::open(&bob.key, key, false, body).as_deref(), Some("psst"));
    // The sender's other devices get it too, filed under the other person.
    assert_eq!(event(&mut a, "message").await["user"]["handle"], json!(bob.handle));
    let _: Done = bob.send("PUT", &format!("/v1/chats/{}/read", ada.handle), json!({ "last": sent.id })).await;
    assert_eq!(event(&mut b, "read").await["handle"], json!(ada.handle));
    let _: Done = ada.act("DELETE", &format!("/v1/messages/{}", sent.id)).await;
    assert_eq!(event(&mut b, "unsent").await["id"], json!(sent.id));

    // A stranger can't make someone's app say they're typing, and hears nothing.
    assert!(other.say(&json!({ "typing": bob.handle }).to_string()).await);
    let quiet = tokio::time::timeout(std::time::Duration::from_millis(1500), event(&mut b, "typing")).await;
    assert!(quiet.is_err(), "typing reached someone who isn't a friend");
    assert_eq!(event(&mut other, "hello").await["online"], json!([]));
    let heard = tokio::time::timeout(std::time::Duration::from_millis(300), other.next()).await;
    assert!(heard.is_err(), "a stranger heard {heard:?}");
}

#[tokio::test]
async fn senders_see_delivered_and_read() {
    let (ada, bob, eve) = (user("ada").await, user("bob").await, user("eve").await);
    befriend(&ada, &bob).await;
    let mut a = ada.live().await;
    event(&mut a, "hello").await;
    let status = async || {
        let talk = ada.talk_with(&bob).await;
        (talk.delivered, talk.read)
    };

    // Bob's app is closed. It gets the messages when it asks for the chat list.
    let first = ada.write_to(&bob, "one").await;
    let second = ada.write_to(&bob, "two").await;
    assert_eq!(status().await, (0, 0));
    bob.chats().await;
    let told = event(&mut a, "delivered").await;
    assert_eq!((&told["handle"], &told["id"]), (&json!(bob.handle), &json!(second.id)));
    assert_eq!(status().await, (second.id, 0));

    // An open app says so itself. That can't be claimed for someone else.
    let (mut b, mut other) = (bob.live().await, eve.live().await);
    event(&mut b, "hello").await;
    let third = ada.write_to(&bob, "three").await;
    assert!(other.say(&json!({ "got": third.id }).to_string()).await);
    event(&mut other, "hello").await;
    assert_eq!(status().await, (second.id, 0));
    event(&mut b, "message").await;
    assert!(b.say(&json!({ "got": third.id }).to_string()).await);
    assert_eq!(event(&mut a, "delivered").await["id"], json!(third.id));

    // Reading part of it, then all of it, and never backwards or beyond the end.
    bob.read_up_to(&ada, first.id).await;
    assert_eq!(event(&mut a, "seen").await["id"], json!(first.id));
    assert_eq!((status().await, bob.chats().await[0].unread), ((third.id, first.id), 3));
    bob.read_up_to(&ada, 1 << 50).await;
    assert_eq!(event(&mut a, "seen").await["id"], json!(third.id));
    bob.read_up_to(&ada, first.id).await;
    assert_eq!(status().await, (third.id, third.id));
    let quiet = tokio::time::timeout(std::time::Duration::from_millis(800), event(&mut a, "seen")).await;
    assert!(quiet.is_err(), "nothing new was read");

    // Whoever answers has read what came before.
    let fourth = ada.write_to(&bob, "four").await;
    let answer = bob.write_to(&ada, "yes").await;
    assert_eq!(status().await, (fourth.id, fourth.id));
    assert!(bob.talk_with(&ada).await.read < answer.id, "Ada hasn't opened it");

    // After blocking, nothing is reported any more.
    ada.write_to(&bob, "five").await;
    let _: Toggled = bob.act("PUT", &format!("/v1/users/{}/block", ada.handle)).await;
    assert!(b.say(&json!({ "got": 1i64 << 50 }).to_string()).await);
    bob.chats().await;
    let quiet = tokio::time::timeout(std::time::Duration::from_millis(800), event(&mut a, "delivered")).await;
    assert!(quiet.is_err());
}

#[tokio::test]
async fn stickers_can_be_made_sent_and_saved() {
    let (ada, bob) = (user("ada").await, user("bob").await);
    befriend(&ada, &bob).await;
    let one = ada.make_sticker(1).await;
    let two = ada.make_sticker(2).await;
    assert_eq!(ada.stickers().await.len(), 2);
    assert!(bob.stickers().await.is_empty());

    // Bob finds it in the chat, opens it and keeps it.
    let body = one.seal(&ada.key, &bob.key.public_key()).unwrap();
    let to_bob = format!("/v1/chats/{}", bob.handle);
    let _: Message = ada.send("POST", &to_bob, json!({ "body": body, "sticker": one.id })).await;
    let talk = bob.talk_with(&ada).await;
    let got = Sticker::from_message(&bob.key, &talk.public_key, false, &talk.items[0].body).unwrap();
    let path = format!("/v1/stickers/{}", got.id);
    let data = bob.get::<StickerData>(&path).await.data;
    assert_eq!(got.open(&data).as_deref(), Some(sticker::sample(1).as_slice()));
    let keep = json!({ "body": got.seal_for_me(&bob.key).unwrap() });
    for _ in 0..2 {
        let _: Done = bob.send("PUT", &format!("{path}/saved"), keep.clone()).await;
    }
    assert_eq!(bob.stickers().await, vec![one.clone()]);

    // Everyone only changes their own collection.
    let _: Done = ada.act("DELETE", &format!("{path}/saved")).await;
    assert_eq!((ada.stickers().await, bob.stickers().await), (vec![two.clone()], vec![one.clone()]));

    let missing = sticker::id_of("nothing");
    assert_eq!(bob.fails("GET", &format!("/v1/stickers/{missing}"), None).await, "not_found");
    assert_eq!(bob.fails("GET", "/v1/stickers/x", None).await, "not_found");
    assert_eq!(bob.fails("PUT", &format!("/v1/stickers/{missing}/saved"), Some(keep.clone())).await, "not_found");
    assert_eq!(bob.fails("PUT", &format!("{path}/saved"), Some(json!({ "body": "key" }))).await, "invalid");
    for bad in [json!({ "data": "<svg>", "body": keep["body"] }), json!({ "data": data, "body": "" })] {
        assert_eq!(bob.fails("POST", "/v1/stickers", Some(bad)).await, "invalid");
    }
    let huge = json!({ "data": "A".repeat(sticker::MAX_TEXT + 1100), "body": keep["body"] });
    assert_eq!(bob.fails("POST", "/v1/stickers", Some(huge)).await, "too_large");
    let bad = json!({ "body": talk.items[0].body, "sticker": "../x" });
    assert_eq!(ada.fails("POST", &to_bob, Some(bad)).await, "invalid");
    // Someone else's sticker can't be uploaded again under a new owner.
    let copy = json!({ "data": data, "body": keep["body"] });
    assert_eq!(bob.fails("POST", "/v1/stickers", Some(copy)).await, "sticker_limited");

    // The largest sticker fits, and the maker's stickers go with the account.
    let (large, data) = Sticker::make(&vec![7; sticker::MAX_BYTES]).unwrap();
    let new = json!({ "data": data, "body": large.seal_for_me(&bob.key).unwrap() });
    let _: Done = bob.send("POST", "/v1/stickers", new).await;
    let _: Done = ada.send("DELETE", "/v1/me", json!({ "confirm_handle": ada.handle })).await;
    assert_eq!(bob.stickers().await, [large]);
    assert_eq!(bob.fails("GET", &path, None).await, "not_found");
}

#[tokio::test]
async fn sticker_making_has_a_daily_limit() {
    let ada = user("ada").await;
    let mut refused = None;
    for n in 0..61 {
        let (made, data) = Sticker::make(&sticker::sample(n)).unwrap();
        // Every third one comes from a keyboard, and stays out of the collection.
        let body = (n % 3 != 0).then(|| made.seal_for_me(&ada.key).unwrap());
        let new = json!({ "data": data, "body": body });
        let answer = ada.raw("POST", "/v1/stickers", Some(new)).await;
        if answer.parse::<Done>().is_err() {
            refused = Some((n, code(&answer)));
            break;
        }
    }
    assert_eq!(refused, Some((60, "sticker_limited".into())));
    assert_eq!(ada.stickers().await.len(), 40);
}

#[tokio::test]
async fn a_flood_on_the_live_connection_is_cut_off() {
    let (ada, bob) = (user("ada").await, user("bob").await);
    let (mut noisy, mut quiet) = (ada.live().await, bob.live().await);
    event(&mut quiet, "hello").await;
    for _ in 0..40 {
        if !noisy.say("junk").await {
            break;
        }
    }
    let ended = async { while noisy.next().await.is_some() {} };
    tokio::time::timeout(std::time::Duration::from_secs(10), ended).await.expect("the flood should be cut off");
    // An ordinary app doesn't notice, and Ada can come back.
    assert!(quiet.say("ping").await);
    event(&mut ada.live().await, "hello").await;
}

#[tokio::test]
async fn followers_see_who_is_online() {
    let (ada, bob) = (user("ada").await, user("bob").await);
    let _: Toggled = ada.act("PUT", &format!("/v1/users/{}/follow", bob.handle)).await;
    let (mut a, mut b) = (ada.live().await, bob.live().await);
    let state = |event: &Value| (event["handle"].as_str().unwrap().to_owned(), event["online"].as_bool().unwrap());
    let is = |online: bool| (bob.handle.clone(), online);
    assert_eq!(state(&event(&mut a, "presence").await), is(true));
    // Bob doesn't follow Ada, so he isn't told about her.
    assert_eq!(event(&mut b, "hello").await["online"], json!([]));

    // A second device changes nothing until both are gone.
    let phone = bob.live().await;
    phone.close().await;
    let _: Done = bob.send("PUT", "/v1/me/online", json!({ "on": false })).await;
    assert_eq!(state(&event(&mut a, "presence").await), is(false));
    assert!(!bob.get::<Me>("/v1/me").await.show_online);
    let _: Done = bob.send("PUT", "/v1/me/online", json!({ "on": true })).await;
    assert_eq!(state(&event(&mut a, "presence").await), is(true));
    b.close().await;
    assert_eq!(state(&event(&mut a, "presence").await), is(false));

    // Following someone who is already online shows it straight away, and
    // blocking takes it away.
    let _back = bob.live().await;
    assert_eq!(state(&event(&mut a, "presence").await), is(true));
    let _: Toggled = ada.act("DELETE", &format!("/v1/users/{}/follow", bob.handle)).await;
    let _: Toggled = ada.act("PUT", &format!("/v1/users/{}/follow", bob.handle)).await;
    assert_eq!(state(&event(&mut a, "presence").await), is(true));
    let _: Toggled = bob.act("PUT", &format!("/v1/users/{}/block", ada.handle)).await;
    assert_eq!(state(&event(&mut a, "presence").await), is(false));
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
    let eve = user("eve").await;
    befriend(&bob, &eve).await;
    bob.write_to(&eve, "hello").await;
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
        ("PUT", format!("/v1/admin/users/{}/username", bob.handle), Some(json!({ "username": "someone_new" }))),
        ("DELETE", format!("/v1/admin/users/{}/username", bob.handle), None),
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
    let chat = eve.chats().await.remove(0);
    assert_eq!((chat.user.display_name.as_str(), chat.user.picture), ("Suspended account", None));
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
async fn a_username_changes_when_its_owner_agrees() {
    let (key, me) = with_password("old_name", "correct horse").await.unwrap();
    assert_eq!(me.rename_to, None);
    let (pat, bob, moderator) = (User { api: api(), key, handle: me.handle }, user("bob").await, moderator());
    befriend(&pat, &bob).await;
    pat.write_to(&bob, "before").await;
    let (mut pats, mut bobs) = (pat.live().await, bob.live().await);
    let suggest = |handle: &str| format!("/v1/admin/users/{handle}/username");
    let lock = |name: &'static str, password: &'static str| {
        let key = &pat.key;
        async move { rivet_client::derive(name, password).await.unwrap().lock(key).unwrap() }
    };
    let accept = |name: &str, lock: Option<PasswordLock>| json!({ "username": name, "password": lock });

    // Nobody can pick a new name by themselves, and taken names are refused.
    let own = accept("new_name", Some(lock("new_name", "correct horse").await));
    assert_eq!(pat.fails("PUT", "/v1/me/username", Some(own.clone())).await, "no_rename");
    let ask = |name: &str| Some(json!({ "username": name }));
    assert_eq!(moderator.fails("PUT", &suggest("old_name"), ask(&bob.handle)).await, "handle_taken");
    for bad in ["x", "admin", "old_name", "no spaces"] {
        assert_eq!(moderator.fails("PUT", &suggest("old_name"), ask(bad)).await, "invalid", "{bad}");
    }

    // A suggestion changes nothing by itself, and can be taken back or declined.
    let _: Done = moderator.send("PUT", &suggest("old_name"), json!({ "username": "New_Name" })).await;
    event(&mut pats, "account").await;
    assert_eq!(pat.get::<Me>("/v1/me").await.rename_to.as_deref(), Some("new_name"));
    assert_eq!(moderator.get::<Profile>("/v1/users/old_name").await.rename_to.as_deref(), Some("new_name"));
    assert_eq!(bob.get::<Profile>("/v1/users/old_name").await.rename_to, None, "only moderators see it");
    let _: Done = moderator.act("DELETE", &suggest("old_name")).await;
    assert_eq!(pat.fails("PUT", "/v1/me/username", Some(own.clone())).await, "no_rename");
    let _: Done = moderator.send("PUT", &suggest("old_name"), json!({ "username": "new_name" })).await;
    let _: Done = pat.act("DELETE", "/v1/me/username").await;
    assert_eq!(pat.get::<Me>("/v1/me").await.rename_to, None);
    assert_eq!(
        pat.api.key_from_password("old_name", "correct horse").await.unwrap().public_key(),
        pat.key.public_key()
    );

    // Agreeing takes the password along, and only to the suggested name.
    let _: Done = moderator.send("PUT", &suggest("old_name"), json!({ "username": "new_name" })).await;
    assert_eq!(pat.fails("PUT", "/v1/me/username", Some(accept("new_name", None))).await, "invalid");
    assert_eq!(pat.fails("PUT", "/v1/me/username", Some(accept("other_name", None))).await, "no_rename");
    let me: Me = pat.send("PUT", "/v1/me/username", own).await;
    assert_eq!((me.handle.as_str(), me.has_password, me.rename_to), ("new_name", true, None));
    assert_eq!(me.display_name, "new_name", "a name that was never changed follows");
    event(&mut bobs, "renamed").await;
    let found = pat.api.key_from_password("new_name", "correct horse").await.unwrap();
    assert_eq!(found.public_key(), pat.key.public_key());
    assert_eq!(pat.api.key_from_password("old_name", "correct horse").await.unwrap_err().code, "wrong_password");
    assert_eq!(bob.fails("GET", "/v1/users/old_name", None).await, "not_found");
    let chat = bob.chats().await.remove(0);
    assert_eq!((chat.user.handle.as_str(), chat.can_chat), ("new_name", true));

    // The old name is only free for the same person.
    assert_eq!(with_password("old_name", "correct horse").await.unwrap_err().code, "handle_taken");
    assert_eq!(moderator.fails("PUT", &suggest(&bob.handle), ask("old_name")).await, "handle_taken");
    let _: Done = moderator.send("PUT", &suggest("new_name"), json!({ "username": "old_name" })).await;
    let back = accept("old_name", Some(lock("old_name", "correct horse").await));
    assert_eq!(pat.send::<Me>("PUT", "/v1/me/username", back).await.handle, "old_name");
    let _: Done = pat.send("DELETE", "/v1/me", json!({ "confirm_handle": "old_name" })).await;
    for name in ["old_name", "new_name"] {
        assert_eq!(with_password(name, "correct horse").await.unwrap_err().code, "handle_taken");
    }

    // Someone else took the name in the meantime. Accounts without a password only agree.
    let _: Done = moderator.send("PUT", &suggest(&bob.handle), json!({ "username": "wanted_name" })).await;
    with_password("wanted_name", "correct horse").await.unwrap();
    assert_eq!(bob.fails("PUT", "/v1/me/username", Some(accept("wanted_name", None))).await, "handle_taken");
    let _: Done = moderator.send("PUT", &suggest(&bob.handle), json!({ "username": "bob_two" })).await;
    let me: Me = bob.send("PUT", "/v1/me/username", accept("bob_two", None)).await;
    assert_eq!((me.handle.as_str(), me.display_name.as_str(), me.has_password), ("bob_two", "bob", false));
}

#[tokio::test]
async fn likes_add_up_on_the_profile() {
    let (ada, bob, moderator) = (user("ada").await, user("bob").await, moderator());
    let likes = || async { bob.get::<Profile>(&format!("/v1/users/{}", ada.handle)).await.likes };
    let (one, two) = (ada.post("one").await, ada.post("two").await);
    for (who, id) in [(&bob, one), (&bob, two), (&ada, two)] {
        let _: Toggled = who.act("PUT", &format!("/v1/posts/{id}/like")).await;
        let _: Toggled = who.act("PUT", &format!("/v1/posts/{id}/like")).await;
    }
    assert_eq!(likes().await, 3);
    let _: Toggled = bob.act("DELETE", &format!("/v1/posts/{one}/like")).await;
    assert_eq!(likes().await, 2);
    // Likes go with the post, once.
    let _: Done = moderator.act("DELETE", &format!("/v1/admin/posts/{two}")).await;
    assert_eq!(likes().await, 0);
    let _: Toggled = bob.act("PUT", &format!("/v1/posts/{one}/like")).await;
    assert_eq!(likes().await, 1);
    let _: Done = bob.send("DELETE", "/v1/me", json!({ "confirm_handle": bob.handle })).await;
    let left = ada.get::<Profile>(&format!("/v1/users/{}", ada.handle)).await;
    assert_eq!(left.likes, 0, "likes of a deleted account are gone");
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
        assert!(accepted <= 90, "the limit never triggered");
    };
    assert_eq!((code.as_str(), accepted), ("rate_limited", 90));
    assert_eq!(ada.get::<Me>("/v1/me").await.display_name, "n89", "the refused change was rolled back");
}

#[tokio::test]
async fn search_users_by_handle() {
    let zed = user("zedekiah").await;
    let found: Page<UserSummary> = zed.get("/v1/search/users?q=%40ZEDEK").await;
    assert!(found.items.iter().any(|u| u.handle == zed.handle));
    assert!(zed.get::<Page<UserSummary>>("/v1/search/users?q=%25").await.items.is_empty());
    assert!(zed.get::<Page<FeedItem>>("/v1/search/posts?q=%22%20OR").await.next.is_none());
}

#[tokio::test]
async fn profile_pictures() {
    use rivet_types::picture::{MAX_BYTES, encode, sample};
    let (ada, bob, moderator) = (user("ada").await, user("bob").await, moderator());
    let set = |shade: u8| json!({ "jpeg": encode(&sample(shade)) });
    let profile = format!("/v1/users/{}", ada.handle);
    assert_eq!(bob.get::<Profile>(&profile).await.picture, None);

    let PictureId { picture: first } = ada.send("PUT", "/v1/me/picture", set(1)).await;
    let id = ada.post("with a face").await;
    assert_eq!(ada.get::<Me>("/v1/me").await.picture, Some(first));
    assert_eq!(bob.get::<Profile>(&profile).await.picture, Some(first));
    assert_eq!(bob.view(id).await.unwrap().author.picture, Some(first));
    let path = |id: i64| format!("/v1/pictures/{id}");
    assert_eq!(bob.get::<Picture>(&path(first)).await.jpeg, encode(&sample(1)));
    // Nobody gets one without an account.
    let anonymous = ada.api.send_raw(None, "GET", &path(first), vec![]).await.unwrap();
    assert_eq!(anonymous.status, 401);

    // A new one replaces the old one everywhere.
    let PictureId { picture: second } = ada.send("PUT", "/v1/me/picture", set(2)).await;
    assert!(second > first);
    assert_eq!(bob.fails("GET", &path(first), None).await, "not_found");
    assert_eq!(bob.view(id).await.unwrap().author.picture, Some(second));

    // Only small, clean, square JPEGs are accepted.
    let mut hidden = sample(3);
    hidden.splice(2..2, *b"\xFF\xE1\x00\x08GPS 12");
    let mut huge = sample(3);
    huge[7] = 0xFF;
    for bad in [hidden, huge, b"<svg onload=alert(1)>".to_vec(), vec![]] {
        assert_eq!(ada.fails("PUT", "/v1/me/picture", Some(json!({ "jpeg": encode(&bad) }))).await, "invalid");
    }
    let large = json!({ "jpeg": encode(&vec![0; MAX_BYTES * 2]) });
    assert_eq!(ada.fails("PUT", "/v1/me/picture", Some(large.clone())).await, "too_large");
    let medium = json!({ "display_name": "a".repeat(9000), "bio": "" });
    assert_eq!(ada.fails("PUT", "/v1/me", Some(medium)).await, "too_large", "other requests stay small");

    // Blocked and suspended people's pictures are gone too.
    let _: Toggled = ada.act("PUT", &format!("/v1/users/{}/block", bob.handle)).await;
    assert_eq!(bob.fails("GET", &path(second), None).await, "not_found");
    assert_eq!(bob.get::<Profile>(&profile).await.picture, None);
    let _: Toggled = ada.act("DELETE", &format!("/v1/users/{}/block", bob.handle)).await;
    assert_eq!(bob.get::<Profile>(&profile).await.picture, Some(second));

    // A moderator can remove one, and only a moderator.
    let admin = format!("/v1/admin/users/{}/picture", ada.handle);
    assert_eq!(bob.fails("DELETE", &admin, None).await, "forbidden");
    let _: Done = moderator.act("DELETE", &admin).await;
    assert_eq!(bob.fails("GET", &path(second), None).await, "not_found");
    assert_eq!(ada.get::<Me>("/v1/me").await.picture, None);

    let PictureId { picture: third } = ada.send("PUT", "/v1/me/picture", set(4)).await;
    let _: Done = ada.act("DELETE", "/v1/me/picture").await;
    assert_eq!(bob.fails("GET", &path(third), None).await, "not_found");
    let PictureId { picture: last } = ada.send("PUT", "/v1/me/picture", set(5)).await;
    let _: Done = ada.send("DELETE", "/v1/me", json!({ "confirm_handle": ada.handle })).await;
    assert_eq!(bob.fails("GET", &path(last), None).await, "not_found");
}

#[tokio::test]
async fn hiding_whom_you_follow() {
    let (ada, bob, eve) = (user("ada").await, user("bob").await, user("eve").await);
    let _: Toggled = ada.act("PUT", &format!("/v1/users/{}/follow", bob.handle)).await;
    let _: Toggled = eve.act("PUT", &format!("/v1/users/{}/follow", bob.handle)).await;
    let following = format!("/v1/users/{}/following", ada.handle);
    let followers = format!("/v1/users/{}/followers", bob.handle);
    let names = |page: Page<UserSummary>| page.items.into_iter().map(|u| u.handle).collect::<Vec<_>>();
    assert_eq!(names(eve.get(&following).await), [bob.handle.as_str()]);
    assert_eq!(names(eve.get(&followers).await).len(), 2);

    let _: Done = ada.send("PUT", "/v1/me/following", json!({ "on": false })).await;
    assert!(!ada.get::<Me>("/v1/me").await.show_following);
    assert!(eve.get::<Profile>(&format!("/v1/users/{}", ada.handle)).await.following_hidden);
    assert_eq!(eve.fails("GET", &following, None).await, "hidden");
    // Bob's list of followers must not give it away either.
    assert_eq!(names(eve.get(&followers).await), [eve.handle.as_str()]);
    // Bob knows who follows him, and Ada still sees everything of her own.
    assert_eq!(names(bob.get(&followers).await).len(), 2);
    assert_eq!(names(ada.get(&followers).await).len(), 2);
    assert_eq!(names(ada.get(&following).await), [bob.handle.as_str()]);
    assert!(!ada.get::<Profile>(&format!("/v1/users/{}", ada.handle)).await.following_hidden);

    let _: Done = ada.send("PUT", "/v1/me/following", json!({ "on": true })).await;
    assert_eq!(names(eve.get(&following).await), [bob.handle.as_str()]);
}

#[tokio::test]
async fn a_closed_phone_can_ask_for_news() {
    let (ada, bob) = (user("ada").await, user("bob").await);
    befriend(&ada, &bob).await;
    let token = json!({ "token": ApiClient::nonce_of::<32>().unwrap() });
    let ask = |token: &Value| {
        let (api, body) = (&ada.api, token.to_string().into_bytes());
        async move { api.send_raw(None, "POST", "/v1/news", body).await.unwrap() }
    };
    assert_eq!(ask(&token).await.status, 401, "an unknown code");
    assert_eq!(ask(&json!({ "token": "short" })).await.status, 400);
    let _: Done = ada.send("PUT", "/v1/me/notify", token.clone()).await;
    let news: News = ask(&token).await.parse().unwrap();
    assert_eq!((news.newest, news.from.len()), (0, 0));

    let sent = bob.write_to(&ada, "are you there?").await;
    let reply = ask(&token).await;
    assert!(!String::from_utf8_lossy(&reply.body).contains(&sent.body), "never the message itself");
    let news: News = reply.parse().unwrap();
    assert_eq!((news.newest, news.from), (sent.id, vec!["bob".to_owned()]));
    let _: Done = ada.send("PUT", &format!("/v1/chats/{}/read", bob.handle), json!({ "last": sent.id })).await;
    assert_eq!(ask(&token).await.parse::<News>().unwrap().newest, 0);

    // Someone else can't switch it off, the owner can.
    let _: Done = bob.send("DELETE", "/v1/me/notify", token.clone()).await;
    assert_eq!(ask(&token).await.status, 200);
    let _: Done = ada.send("DELETE", "/v1/me/notify", token.clone()).await;
    assert_eq!(ask(&token).await.status, 401);

    // Old phones make room, and a deleted account leaves none behind.
    let _: Done = ada.send("PUT", "/v1/me/notify", token.clone()).await;
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let mut newest = token.clone();
    for _ in 0..8 {
        newest = json!({ "token": ApiClient::nonce_of::<32>().unwrap() });
        let _: Done = ada.send("PUT", "/v1/me/notify", newest.clone()).await;
    }
    assert_eq!((ask(&token).await.status, ask(&newest).await.status), (401, 200));
    let _: Done = ada.send("DELETE", "/v1/me", json!({ "confirm_handle": ada.handle })).await;
    assert_eq!(ask(&newest).await.status, 401);
}

/// A file that only has the right beginning, different for every `n`.
fn sample(kind: FileKind, n: u8, size: usize) -> File {
    let mut data = match kind {
        FileKind::Video => b"\0\0\0\x10ftypisom0000".to_vec(),
        _ => vec![0xFF, 0xD8, 0xFF, 0xE0],
    };
    if kind == FileKind::Video {
        data.extend(((size - 16) as u32).to_be_bytes());
        data.extend(b"mdat");
    }
    data.resize(size, n);
    File::new(kind, data).unwrap()
}

async fn fetch(url: &str) -> (u16, Vec<u8>) {
    let answer = rivet_client::http_builder().build().unwrap().get(url).send().await.unwrap();
    (answer.status().as_u16(), answer.bytes().await.unwrap().to_vec())
}

/// Deleting files happens just after the answer.
async fn wait_until_gone(url: &str) {
    for _ in 0..50 {
        if fetch(url).await.0 == 404 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("still there: {url}");
}

impl User {
    async fn upload(&self, files: &[File]) -> Vec<String> {
        self.api.upload(&self.key, files, |_| true).await.unwrap()
    }
}

#[tokio::test]
async fn photos_can_be_posted_and_go_with_the_post() {
    let (ada, bob) = (user("ada").await, user("bob").await);
    let ids = ada.upload(&[sample(FileKind::Photo, 1, 5000), sample(FileKind::Photo, 2, 70_000)]).await;
    let photos = json!([{ "id": ids[0], "width": 40, "height": 30 }, { "id": ids[1], "width": 30, "height": 40 }]);
    // A stranger can't use them, and neither can a post that names one twice.
    let theirs = json!({ "photos": photos });
    assert_eq!(bob.fails("POST", "/v1/posts", Some(theirs.clone())).await, "upload_missing");
    let twice = json!({ "photos": [photos[0], photos[0]] });
    assert_eq!(ada.fails("POST", "/v1/posts", Some(twice)).await, "upload_missing");
    let as_video = json!({ "video": { "id": ids[0] } });
    assert_eq!(ada.fails("POST", "/v1/posts", Some(as_video)).await, "upload_missing");

    let post = ada.send::<FeedItem>("POST", "/v1/posts", theirs.clone()).await.post.unwrap();
    assert_eq!((post.photos.len(), post.photos[1].width, post.photos[1].height), (2, 30, 40));
    assert!(post.media.is_none());
    assert_eq!(ada.fails("POST", "/v1/posts", Some(theirs)).await, "upload_missing", "a file is used once");

    let seen = bob.view(post.id).await.unwrap();
    assert_eq!(seen.photos[0].url, post.photos[0].url, "links stay the same, so apps can keep the file");
    let (status, data) = fetch(&seen.photos[1].url).await;
    assert_eq!((status, data.len()), (200, 70_000));
    // The link opens this one file and nothing else.
    assert_eq!(fetch(&seen.photos[0].url.replace(&ids[0], &ids[1])).await.0, 403);
    assert!(matches!(fetch(seen.photos[0].url.split('?').next().unwrap()).await.0, 401 | 403));

    // Photos also go in replies, and inside quotes of the post.
    let id = ada.upload(&[sample(FileKind::Photo, 3, 900)]).await.remove(0);
    let reply = json!({ "reply_to": post.id, "photos": [{ "id": id, "width": 5, "height": 5 }] });
    assert_eq!(ada.send::<FeedItem>("POST", "/v1/posts", reply).await.post.unwrap().photos.len(), 1);
    let quote: FeedItem = bob.send("POST", "/v1/posts", json!({ "body": "look", "quote_of": post.id })).await;
    assert_eq!(quote.post.unwrap().quoted.unwrap().post.unwrap().photos.len(), 2);

    let _: Done = bob.send("POST", "/v1/reports", json!({ "post_id": post.id, "reason": "spam" })).await;
    let open: Page<Report> = moderator().get("/v1/admin/reports").await;
    assert_eq!(open.items.iter().find(|r| r.post_id == Some(post.id)).unwrap().post_photos.len(), 2);

    let _: Done = ada.act("DELETE", &format!("/v1/posts/{}", post.id)).await;
    for photo in &seen.photos {
        wait_until_gone(&photo.url).await;
    }
}

#[tokio::test]
async fn videos_can_be_posted_as_clips() {
    let ada = user("ada").await;
    let ids = ada.upload(&[sample(FileKind::Video, 1, 300_000), sample(FileKind::Cover, 2, 4000)]).await;
    let both = json!({ "video": { "id": ids[0] }, "media_url": "https://example.org/a.mp4" });
    assert_eq!(ada.fails("POST", "/v1/posts", Some(both)).await, "invalid");
    let new = json!({ "body": "my clip", "video": { "id": ids[0], "cover": ids[1] } });
    let post = ada.send::<FeedItem>("POST", "/v1/posts", new).await.post.unwrap();
    let media = post.media.unwrap();
    assert_eq!(fetch(&media.url).await.1.len(), 300_000);
    assert_eq!(fetch(media.poster.as_ref().unwrap()).await.1.len(), 4000);
    assert!(media.in_clips);
    // Or only as a post.
    let ids = ada.upload(&[sample(FileKind::Video, 3, 5000)]).await;
    let new = json!({ "body": "not a clip", "video": { "id": ids[0] }, "feed_only": true });
    let quiet = ada.send::<FeedItem>("POST", "/v1/posts", new).await.post.unwrap();
    assert!(!quiet.media.unwrap().in_clips);
    let page = |path: String| {
        let ada = &ada;
        async move { ada.get::<Page<FeedItem>>(&path).await.items.iter().map(|i| i.item_id).collect::<Vec<_>>() }
    };
    assert_eq!(page(format!("/v1/users/{}/posts?tab=clips", ada.handle)).await, [post.id]);
    // Clips and posts are two separate things.
    assert_eq!(page(format!("/v1/users/{}/posts", ada.handle)).await, [quiet.id]);
    for feed in ["/v1/feed/home", "/v1/feed/recent"] {
        let shown = page(feed.into()).await;
        assert!(shown.contains(&quiet.id) && !shown.contains(&post.id), "{feed}");
    }
    let all = page("/v1/feed/clips".into()).await;
    assert!(all.contains(&post.id) && !all.contains(&quiet.id));
    // Everything goes with the account.
    let _: Done = ada.send("DELETE", "/v1/me", json!({ "confirm_handle": ada.handle })).await;
    wait_until_gone(&media.url).await;
    wait_until_gone(media.poster.as_ref().unwrap()).await;
}

#[tokio::test]
async fn uploads_are_checked() {
    let ada = user("ada").await;
    let good = sample(FileKind::Photo, 1, 5000).describe();
    let ask = |change: Value| {
        let mut file = serde_json::to_value(&good).unwrap();
        file.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        json!({ "files": [file] })
    };
    for bad in [
        json!({ "size": 0 }),
        json!({ "size": -5 }),
        json!({ "size": 3_000_001 }),
        json!({ "kind": "video" }),
        json!({ "format": "mp4" }),
        json!({ "format": "svg" }),
        json!({ "sha256": "../../x" }),
        json!({ "sha256": "é".repeat(32) }),
        json!({ "kind": "video", "format": "mp4", "size": 60_000_001 }),
    ] {
        assert_eq!(ada.fails("POST", "/v1/uploads", Some(ask(bad.clone()))).await, "invalid", "{bad}");
    }
    let many = json!({ "files": vec![&good; 5] });
    assert_eq!(ada.fails("POST", "/v1/uploads", Some(many)).await, "invalid");
    assert_eq!(ada.fails("POST", "/v1/uploads", Some(json!({ "files": [] }))).await, "invalid");

    // The permission is for exactly this content.
    let permits: Uploads = ada.send("POST", "/v1/uploads", ask(json!({}))).await;
    let permit = &permits.files[0];
    assert!(ada.api.put(permit, vec![7; 5000].into(), |_| true).await.is_err());
    let post = json!({ "photos": [{ "id": permit.id, "width": 5, "height": 5 }] });
    assert_eq!(ada.fails("POST", "/v1/posts", Some(post)).await, "upload_missing");

    // Something else that was announced as a photo is refused when it's used.
    let page = b"<html><script>alert(1)</script></html>".to_vec();
    let sha256 = {
        let mut hash = String::new();
        for b in rivet_types::signing::sha256(&page) {
            hash += &format!("{b:02x}");
        }
        hash
    };
    let permits: Uploads = ada.send("POST", "/v1/uploads", ask(json!({ "size": page.len(), "sha256": sha256 }))).await;
    ada.api.put(&permits.files[0], page.into(), |_| true).await.unwrap();
    let post = json!({ "photos": [{ "id": permits.files[0].id, "width": 5, "height": 5 }] });
    assert_eq!(ada.fails("POST", "/v1/posts", Some(post)).await, "invalid");

    // Nobody can write down an upload as if it were a link.
    let forged = json!({ "media_url": format!("upload:{}", permit.id) });
    assert_eq!(ada.fails("POST", "/v1/posts", Some(forged)).await, "invalid");
}

#[tokio::test]
async fn every_copy_of_a_file_is_deleted() {
    let ada = user("ada").await;
    let photo = vec![0xFF, 0xD8, 0xFF, 0xE0, 9, 9, 9, 9];
    let photo = File::new(FileKind::Photo, [photo, vec![1; 3000]].concat()).unwrap();
    let permits: Uploads = ada.send("POST", "/v1/uploads", json!({ "files": [photo.describe()] })).await;
    let permit = &permits.files[0];
    let data = [vec![0xFF, 0xD8, 0xFF, 0xE0, 9, 9, 9, 9], vec![1; 3000]].concat();
    // A permit can be used more than once, and the host keeps every copy.
    for _ in 0..3 {
        ada.api.put(permit, data.clone().into(), |_| true).await.unwrap();
    }
    let new = json!({ "photos": [{ "id": permit.id, "width": 5, "height": 5 }] });
    let post = ada.send::<FeedItem>("POST", "/v1/posts", new).await.post.unwrap();
    let _: Done = ada.act("DELETE", &format!("/v1/posts/{}", post.id)).await;
    wait_until_gone(&post.photos[0].url).await;
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert_eq!(fetch(&post.photos[0].url).await.0, 404);
}

#[tokio::test]
async fn unfinished_uploads_are_limited() {
    let ada = user("ada").await;
    let mut file = serde_json::to_value(sample(FileKind::Video, 1, 100).describe()).unwrap();
    file["size"] = json!(60_000_000);
    let _: Uploads = ada.send("POST", "/v1/uploads", json!({ "files": vec![&file; 3] })).await;
    assert_eq!(ada.fails("POST", "/v1/uploads", Some(json!({ "files": [file] }))).await, "uploads_waiting");
    let cleo = user("cleo").await;
    let small = sample(FileKind::Photo, 1, 100).describe();
    for _ in 0..6 {
        let _: Uploads = cleo.send("POST", "/v1/uploads", json!({ "files": vec![&small; 4] })).await;
    }
    assert_eq!(cleo.fails("POST", "/v1/uploads", Some(json!({ "files": [small] }))).await, "uploads_waiting");
    let bob = user("bob").await;
    let _: Uploads = bob.send("POST", "/v1/uploads", json!({ "files": [file] })).await;
}

#[tokio::test]
async fn banners_can_be_changed() {
    let (ada, bob) = (user("ada").await, user("bob").await);
    let path = format!("/v1/users/{}", ada.handle);
    assert_eq!(bob.get::<Profile>(&path).await.banner, None);
    let _: Done = ada.send("PUT", "/v1/me/banner", json!({ "look": 3 })).await;
    assert_eq!(bob.get::<Profile>(&path).await.banner, Some(Banner::Look(3)));
    assert_eq!(ada.fails("PUT", "/v1/me/banner", Some(json!({ "look": BANNER_LOOKS }))).await, "invalid");

    let photo = ada.upload(&[sample(FileKind::Photo, 1, 5000)]).await.remove(0);
    assert_eq!(ada.fails("PUT", "/v1/me/banner", Some(json!({ "upload": photo }))).await, "upload_missing");
    let mut old = String::new();
    for n in 0..2 {
        let id = ada.upload(&[sample(FileKind::Banner, n, 5000)]).await.remove(0);
        let _: Done = ada.send("PUT", "/v1/me/banner", json!({ "upload": id })).await;
        let Some(Banner::Url(url)) = bob.get::<Profile>(&path).await.banner else { panic!("no picture") };
        assert_eq!(fetch(&url).await.0, 200);
        if n == 1 {
            wait_until_gone(&old).await;
        }
        old = url;
    }
    // A blocked person doesn't see it, and a moderator can take it away.
    let _: Toggled = ada.act("PUT", &format!("/v1/users/{}/block", bob.handle)).await;
    assert_eq!(bob.get::<Profile>(&path).await.banner, None);
    let away = format!("/v1/admin/users/{}/banner", ada.handle);
    assert_eq!(bob.fails("DELETE", &away, None).await, "forbidden");
    let _: Done = moderator().act("DELETE", &away).await;
    assert_eq!(ada.get::<Profile>(&path).await.banner, None);
    wait_until_gone(&old).await;
}

/// Guards the free tier: these ceilings only move on purpose.
#[tokio::test]
async fn a_conversation_comes_with_the_replies_below_it() {
    let (ada, bob, eve) = (user("ada").await, user("bob").await, user("eve").await);
    let answer = |who: &'static str, to: i64| {
        let from = if who == "ada" { &ada } else { &bob };
        async move {
            from.send::<FeedItem>("POST", "/v1/posts", json!({ "body": format!("{who} to {to}"), "reply_to": to }))
                .await
                .item_id
        }
    };
    let top = ada.post("top").await;
    let one = answer("bob", top).await;
    let two = answer("ada", one).await;
    let three = answer("bob", two).await;
    let other = answer("ada", top).await;
    let talk = |who: &'static str, cursor: String| {
        let from = if who == "eve" { &eve } else { &ada };
        async move {
            let page: Page<FeedItem> = from.get(&format!("/v1/posts/{top}/conversation{cursor}")).await;
            (page.items.iter().map(|i| i.item_id).collect::<Vec<_>>(), page.next)
        }
    };
    assert_eq!(talk("ada", String::new()).await, (vec![one, two, three, other], None));
    // Someone you blocked is gone, and so is what was said below them.
    let _: Toggled = eve.act("PUT", &format!("/v1/users/{}/block", bob.handle)).await;
    assert_eq!(talk("eve", String::new()).await.0, [other]);
    let _: Done = ada.act("DELETE", &format!("/v1/posts/{two}")).await;
    assert_eq!(talk("ada", String::new()).await.0, [one, other]);

    // Pages are counted in direct replies, and nothing comes twice.
    let mut wanted = vec![one, other];
    for n in 0..20 {
        let id = answer(if n % 2 == 0 { "ada" } else { "bob" }, top).await;
        wanted.push(id);
    }
    wanted.push(answer("bob", wanted[21]).await);
    wanted.sort_unstable();
    let (mut found, mut next) = talk("ada", String::new()).await;
    assert!(next.is_some());
    while let Some(cursor) = next {
        let (more, after) = talk("ada", format!("?cursor={cursor}")).await;
        found.extend(more);
        next = after;
    }
    found.sort_unstable();
    assert_eq!(found, wanted);
}

impl User {
    async fn news(&self) -> Vec<(ActivityKind, String, Option<i64>, bool)> {
        let page: Page<Activity> = self.get("/v1/activity").await;
        page.items.into_iter().map(|a| (a.kind, a.user.handle, a.post_id, a.seen)).collect()
    }
    async fn unseen(&self) -> i64 {
        self.get::<Unseen>("/v1/activity/unseen").await.count
    }
}

#[tokio::test]
async fn activity_shows_what_others_did() {
    use ActivityKind::*;
    let (ada, bob) = (user("ada").await, user("bob").await);
    let id = ada.post("look at me").await;
    let mut live = ada.live().await;
    let like = format!("/v1/posts/{id}/like");
    let _: Toggled = ada.act("PUT", &like).await;
    assert_eq!(ada.unseen().await, 0, "what you do yourself isn't news");
    let _: Toggled = bob.act("PUT", &like).await;
    event(&mut live, "activity").await;
    let _: Toggled = bob.act("PUT", &like).await;
    let reply = bob.send::<FeedItem>("POST", "/v1/posts", json!({ "body": "hi", "reply_to": id })).await.item_id;
    let quote = bob.send::<FeedItem>("POST", "/v1/posts", json!({ "body": "see", "quote_of": id })).await.item_id;
    let _: Toggled = bob.act("PUT", &format!("/v1/posts/{id}/repost")).await;
    let _: Toggled = bob.act("PUT", &format!("/v1/users/{}/follow", ada.handle)).await;
    let who = || bob.handle.clone();
    let all = |seen| {
        vec![
            (Follow, who(), None, seen),
            (Repost, who(), Some(id), seen),
            (Quote, who(), Some(quote), seen),
            (Reply, who(), Some(reply), seen),
            (Like, who(), Some(id), seen),
        ]
    };
    assert_eq!(ada.news().await, all(false));
    assert_eq!(ada.unseen().await, 5);
    assert_eq!(bob.unseen().await, 0);
    let page: Page<Activity> = ada.get("/v1/activity").await;
    assert_eq!((page.items[3].text.as_str(), page.items[4].text.as_str()), ("hi", "look at me"));
    let _: Done = ada.send("PUT", "/v1/activity", json!({ "last": page.items[0].id })).await;
    assert_eq!((ada.unseen().await, ada.news().await), (0, all(true)));

    // What's undone disappears.
    let _: Toggled = bob.act("DELETE", &like).await;
    let _: Toggled = bob.act("DELETE", &format!("/v1/posts/{id}/repost")).await;
    let _: Done = bob.act("DELETE", &format!("/v1/posts/{reply}")).await;
    let _: Toggled = bob.act("DELETE", &format!("/v1/users/{}/follow", ada.handle)).await;
    assert_eq!(ada.news().await, [(Quote, who(), Some(quote), true)]);
    let _: Toggled = ada.act("PUT", &format!("/v1/users/{}/block", bob.handle)).await;
    assert!(ada.news().await.is_empty());
}

#[tokio::test]
async fn stories_can_be_seen_answered_and_removed() {
    let (ada, bob, eve, moderator) = (user("ada").await, user("bob").await, user("eve").await, moderator());
    befriend(&ada, &bob).await;
    let ids = ada.upload(&[sample(FileKind::Photo, 1, 2000)]).await;
    for bad in [json!({ "text": "nothing" }), json!({ "photo": ids[0], "video": { "id": ids[0] } })] {
        assert_eq!(ada.fails("POST", "/v1/stories", Some(bad)).await, "invalid");
    }
    let new = json!({ "photo": ids[0], "text": "good morning", "place": 40 });
    let _: Done = ada.send("POST", "/v1/stories", new.clone()).await;
    assert_eq!(ada.fails("POST", "/v1/stories", Some(new)).await, "upload_missing", "a file is used once");
    let film = ada.upload(&[sample(FileKind::Video, 2, 9000), sample(FileKind::Cover, 3, 900)]).await;
    let _: Done = ada.send("POST", "/v1/stories", json!({ "video": { "id": film[0], "cover": film[1] } })).await;

    // Followers get them in their row, others find them on the profile.
    let mine: Page<Stories> = ada.get("/v1/stories").await;
    assert!(mine.items[0].items.iter().all(|s| s.seen && s.views == Some(0)));
    let row: Page<Stories> = bob.get("/v1/stories").await;
    assert_eq!((row.items.len(), row.items[0].user.handle.as_str()), (1, ada.handle.as_str()));
    let [first, second] = row.items[0].items.as_slice() else { panic!("two stories") };
    assert_eq!(
        (first.text.as_str(), first.place, first.video, first.seen, first.views),
        ("good morning", 40, false, false, None)
    );
    assert!(second.video && second.cover.is_some());
    assert_eq!(fetch(&first.url).await.1.len(), 2000);
    assert!(eve.get::<Page<Stories>>("/v1/stories").await.items.is_empty());
    let of = format!("/v1/users/{}/stories", ada.handle);
    assert_eq!(eve.get::<Page<Stories>>(&of).await.items[0].items.len(), 2);

    // Views count once, and only the author sees by whom.
    for _ in 0..2 {
        let _: Done = bob.send("PUT", "/v1/stories/seen", json!({ "ids": [first.id, first.id] })).await;
    }
    let _: Done = ada.send("PUT", "/v1/stories/seen", json!({ "ids": [first.id] })).await;
    assert!(bob.get::<Page<Stories>>("/v1/stories").await.items[0].items[0].seen);
    assert_eq!(ada.get::<Page<Stories>>("/v1/stories").await.items[0].items[0].views, Some(1));
    let viewers = format!("/v1/stories/{}/viewers", first.id);
    let seen: Page<UserSummary> = ada.get(&viewers).await;
    assert_eq!(seen.items.iter().map(|u| u.handle.as_str()).collect::<Vec<_>>(), [bob.handle.as_str()]);
    assert!(bob.get::<Page<UserSummary>>(&viewers).await.items.is_empty());

    // An answer goes to their chat and says so.
    let body = chat::seal(&bob.key, &ada.key.public_key(), "nice!").unwrap();
    let to = |story: i64| json!({ "body": body, "story": story });
    let sent: Message = bob.send("POST", &format!("/v1/chats/{}", ada.handle), to(first.id)).await;
    assert_eq!(sent.story, Some(first.id));
    assert_eq!(ada.talk_with(&bob).await.items[0].story, Some(first.id));
    let back = chat::seal(&ada.key, &bob.key.public_key(), "thanks").unwrap();
    let wrong = json!({ "body": back, "story": first.id });
    let sent: Message = ada.send("POST", &format!("/v1/chats/{}", bob.handle), wrong).await;
    assert_eq!(sent.story, None, "that isn't Bob's story");

    // Blocked people see nothing. Only the author and moderators can remove one.
    let _: Toggled = ada.act("PUT", &format!("/v1/users/{}/block", eve.handle)).await;
    assert!(eve.get::<Page<Stories>>(&of).await.items.is_empty());
    let path = format!("/v1/stories/{}", first.id);
    assert_eq!(bob.fails("DELETE", &path, None).await, "not_found");
    assert_eq!(bob.fails("DELETE", &format!("/v1/admin/stories/{}", first.id), None).await, "forbidden");
    let _: Done = ada.act("DELETE", &path).await;
    wait_until_gone(&first.url).await;
    let _: Done = moderator.act("DELETE", &format!("/v1/admin/stories/{}", second.id)).await;
    wait_until_gone(&second.url).await;
    assert!(bob.get::<Page<Stories>>("/v1/stories").await.items.is_empty());
    // They go with the account, too.
    let ids = ada.upload(&[sample(FileKind::Photo, 4, 2000)]).await;
    let _: Done = ada.send("POST", "/v1/stories", json!({ "photo": ids[0] })).await;
    let last = bob.get::<Page<Stories>>("/v1/stories").await.items[0].items[0].url.clone();
    let _: Done = ada.send("DELETE", "/v1/me", json!({ "confirm_handle": ada.handle })).await;
    wait_until_gone(&last).await;
}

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
    // Two of the rows tell the author (the list behind the bell).
    report.push(("like", cost(&bob.raw("PUT", &format!("/v1/posts/{id}/like"), None).await), 65, 6));
    report.push(("repost", cost(&bob.raw("PUT", &format!("/v1/posts/{id}/repost"), None).await), 65, 9));
    // A little more than the others: it looks for a block again inside the write.
    report.push(("follow", cost(&bob.raw("PUT", &format!("/v1/users/{}/follow", ada.handle), None).await), 70, 8));
    report.push(("conversation", cost(&ada.raw("GET", &format!("/v1/posts/{id}/conversation"), None).await), 100, 0));
    report.push(("activity", cost(&ada.raw("GET", "/v1/activity", None).await), 80, 0));
    report.push(("unseen", cost(&ada.raw("GET", "/v1/activity/unseen", None).await), 40, 0));
    report.push(("stories", cost(&ada.raw("GET", "/v1/stories", None).await), 20, 0));
    report.push(("home", cost(&ada.raw("GET", "/v1/feed/home", None).await), 700, 0));
    report.push(("recent", cost(&ada.raw("GET", "/v1/feed/recent", None).await), 400, 0));
    report.push(("clips", cost(&ada.raw("GET", "/v1/feed/clips", None).await), 400, 0));
    report.push(("search", cost(&ada.raw("GET", "/v1/search/posts?q=budget", None).await), 500, 0));
    let _: Toggled = bob.act("PUT", &format!("/v1/users/{}/follow", ada.handle)).await;
    let body = chat::seal(&ada.key, &bob.key.public_key(), "how much does this cost").unwrap();
    let to_bob = format!("/v1/chats/{}", bob.handle);
    report.push(("message", cost(&ada.raw("POST", &to_bob, Some(json!({ "body": body }))).await), 60, 8));
    report.push(("chat", cost(&bob.raw("GET", &format!("/v1/chats/{}", ada.handle), None).await), 120, 0));
    // The first time, it notes that the message was delivered.
    report.push(("chats, new message", cost(&bob.raw("GET", "/v1/chats", None).await), 80, 1));
    report.push(("chats", cost(&bob.raw("GET", "/v1/chats", None).await), 60, 0));
    let (made, data) = Sticker::make(&sticker::sample(1)).unwrap();
    let new = json!({ "data": data, "body": made.seal_for_me(&ada.key).unwrap() });
    report.push(("new sticker", cost(&ada.raw("POST", "/v1/stickers", Some(new)).await), 40, 9));
    report.push(("stickers", cost(&ada.raw("GET", "/v1/stickers", None).await), 10, 0));
    report.push(("sticker", cost(&bob.raw("GET", &format!("/v1/stickers/{}", made.id), None).await), 10, 0));
    let body = made.seal(&ada.key, &bob.key.public_key()).unwrap();
    let sent = ada.raw("POST", &to_bob, Some(json!({ "body": body, "sticker": made.id }))).await;
    report.push(("send sticker", cost(&sent), 60, 9));
    let face = json!({ "jpeg": rivet_types::picture::encode(&rivet_types::picture::sample(1)) });
    report.push(("new picture", cost(&ada.raw("PUT", "/v1/me/picture", Some(face)).await), 60, 6));
    let face = ada.get::<Me>("/v1/me").await.picture.unwrap();
    let photos: Vec<File> = (1..=4).map(|n| sample(FileKind::Photo, n, 2000)).collect();
    let new = json!({ "files": photos.iter().map(File::describe).collect::<Vec<_>>() });
    // Each file looks at what this account hasn't finished, 24 at most.
    report.push(("permit 4 photos", cost(&ada.raw("POST", "/v1/uploads", Some(new)).await), 90, 25));
    let ids = ada.upload(&photos).await;
    let new =
        json!({ "photos": ids.iter().map(|id| json!({ "id": id, "width": 4, "height": 3 })).collect::<Vec<_>>() });
    let posted = ada.raw("POST", "/v1/posts", Some(new)).await;
    let id = posted.parse::<FeedItem>().unwrap().item_id;
    report.push(("post 4 photos", cost(&posted), 100, 25));
    report.push(("delete 4 photos", cost(&ada.raw("DELETE", &format!("/v1/posts/{id}"), None).await), 60, 25));
    report.push(("picture", cost(&bob.raw("GET", &format!("/v1/pictures/{face}"), None).await), 10, 0));
    for (name, (read, written), max_read, max_written) in &report {
        println!("COST {name}: {read} rows read, {written} rows written");
        assert!(read <= max_read && written <= max_written, "{name} costs {read} reads, {written} writes");
    }
}
