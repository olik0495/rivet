//! A quick check of a deployed server. It makes two temporary accounts, uses
//! them, and deletes them again:
//!   RIVET_TEST_API=https://... cargo test -p rivet-e2e --test live -- --ignored
#![allow(clippy::unwrap_used)]
use rivet_client::{ApiClient, Keypair, chat, upload::File};
use rivet_types::{api::*, upload::FileKind};
use serde_json::{Value, json};

struct User {
    api: ApiClient,
    key: Keypair,
    handle: String,
}

impl User {
    async fn new(name: &str) -> Self {
        let origin = std::env::var("RIVET_TEST_API").expect("set RIVET_TEST_API to the server's address");
        let api = ApiClient::new(&origin, false).unwrap();
        let handle = format!("{name}_{}", api.now() % 100_000_000);
        let key = Keypair::generate().unwrap();
        let lock = rivet_client::derive(&handle, "a passing check").await.unwrap().lock(&key).unwrap();
        let new = Signup { handle: handle.clone(), display_name: "Server check".into(), password: Some(lock) };
        let _: Me = api.call(&key, "POST", "/v1/signup", Some(&new)).await.unwrap();
        Self { api, key, handle }
    }
    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        self.api.call(&self.key, method, path, body.as_ref()).await.map_err(|e| format!("{} ({})", e.code, e.message))
    }
    async fn delete(&self) {
        self.call("DELETE", "/v1/me", Some(json!({ "confirm_handle": self.handle }))).await.unwrap();
    }
}

/// For a minute or two after a deployment, Cloudflare still sends some requests
/// to the old version. Waits until only the new one answers, because every try
/// uses up two of the five new accounts allowed per address and day.
async fn all_new() {
    let origin = std::env::var("RIVET_TEST_API").expect("set RIVET_TEST_API to the server's address");
    let api = ApiClient::new(&origin, false).unwrap();
    let mut in_a_row = 0;
    for _ in 0..300 {
        let health = api.send_raw(None, "GET", "/health", vec![]).await.unwrap().parse::<Value>().unwrap();
        in_a_row = if health["version"] == env!("CARGO_PKG_VERSION") { in_a_row + 1 } else { 0 };
        if in_a_row == 20 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    panic!("{origin} doesn't run version {}", env!("CARGO_PKG_VERSION"));
}

async fn use_it(a: &User, b: &User) -> Result<(), String> {
    let expect = |ok: bool, what: &str| if ok { Ok(()) } else { Err(what.to_owned()) };
    a.api.login(&a.key).await.map_err(|e| format!("{} ({})", e.code, e.message))?;
    let found = a
        .api
        .key_from_password(&a.handle, "a passing check")
        .await
        .map_err(|e| format!("{} ({})", e.code, e.message))?;
    expect(found.public_key() == a.key.public_key(), "the password opened another account")?;
    expect(a.api.key_from_password(&a.handle, "a wrong guess").await.is_err(), "a wrong password worked")?;

    // A copied request works once, a changed or unsigned one never.
    let body = json!({ "body": "Checking the server" }).to_string().into_bytes();
    let (now, nonce) = (a.api.now(), ApiClient::nonce().unwrap());
    let mut answers = Vec::new();
    for (key, ts) in [(Some(&a.key), now), (Some(&a.key), now), (Some(&a.key), now - 600), (None, now)] {
        let signed = key.map(|k| (k, ts, nonce.as_str()));
        answers.push(
            a.api
                .send_raw(signed, "POST", "/v1/posts", body.clone())
                .await
                .map_err(|e| format!("{} ({})", e.code, e.message))?,
        );
    }
    let codes: Vec<u16> = answers.iter().map(|r| r.status).collect();
    expect(codes[0] == 200 && codes[1..].iter().all(|c| (400..500).contains(c)), &format!("replay checks: {codes:?}"))?;
    let post =
        answers[0].parse::<FeedItem>().map_err(|e| format!("{} ({})", e.code, e.message))?.post.ok_or("no post")?.id;

    let page = |v: Value| v["items"].as_array().map_or(0, Vec::len);
    b.call("PUT", &format!("/v1/users/{}/follow", a.handle), None).await?;
    b.call("PUT", &format!("/v1/posts/{post}/like"), None).await?;
    b.call("PUT", &format!("/v1/posts/{post}/like"), None).await?;
    b.call("PUT", &format!("/v1/posts/{post}/repost"), None).await?;
    b.call("POST", "/v1/posts", Some(json!({ "body": "Got it", "reply_to": post }))).await?;
    let thread = a
        .api
        .get::<Thread>(&a.key, &format!("/v1/posts/{post}"))
        .await
        .map_err(|e| format!("{} ({})", e.code, e.message))?;
    let seen = thread.items.last().and_then(|i| i.post.as_ref()).ok_or("the post is missing")?;
    expect((seen.likes, seen.reposts, seen.replies) == (1, 1, 1), "the counters are wrong")?;
    for path in ["/v1/feed/home", "/v1/feed/recent", "/v1/feed/popular", "/v1/feed/clips"] {
        let items = page(b.call("GET", path, None).await?);
        expect(items > 0 || path.ends_with("clips") || path.ends_with("popular"), path)?;
    }
    // Chat and the online dot, over a live connection.
    a.call("PUT", &format!("/v1/users/{}/follow", b.handle), None).await?;
    let mut line = b.api.live(&b.key).await.map_err(|e| format!("{} ({})", e.code, e.message))?;
    let _other = a.api.live(&a.key).await.map_err(|e| format!("{} ({})", e.code, e.message))?;
    let body = chat::seal(&a.key, &b.key.public_key(), "Can you hear me?")
        .map_err(|e| format!("{} ({})", e.code, e.message))?;
    a.call("POST", &format!("/v1/chats/{}", b.handle), Some(json!({ "body": body }))).await?;
    let (mut online, mut heard) = (false, false);
    while !(online && heard) {
        let next = tokio::time::timeout(std::time::Duration::from_secs(15), line.next()).await;
        let text = next.map_err(|_| "nothing came in live")?.ok_or("the live connection closed")?;
        let event: Value = serde_json::from_str(&text).unwrap_or_default();
        online |= event["type"] == "presence" && event["online"] == true;
        heard |= event["message"]["body"]
            .as_str()
            .and_then(|body| chat::open(&b.key, &a.key.public_key(), false, body))
            .is_some_and(|t| t == "Can you hear me?");
    }
    let theirs = b.call("DELETE", &format!("/v1/posts/{post}"), None).await;
    expect(theirs.is_err(), "someone else could delete the post")?;
    expect(a.call("GET", "/v1/admin/reports", None).await.is_err(), "anyone can read reports")?;
    expect(b.call("POST", "/v1/posts", Some(json!({ "body": "x".repeat(301) }))).await.is_err(), "too long a post")?;
    a.call("DELETE", &format!("/v1/posts/{post}"), None).await?;
    share_a_photo(a, b).await
}

/// Sends a photo to the real storage, looks at it, and deletes it.
async fn share_a_photo(a: &User, b: &User) -> Result<(), String> {
    let data = [vec![0xFF, 0xD8, 0xFF, 0xE0], vec![7; 4000]].concat();
    let photo = File::new(FileKind::Photo, data.clone()).map_err(|e| e.message.to_string())?;
    let ids = a.api.upload(&a.key, &[photo], |_| true).await.map_err(|e| format!("{} ({})", e.code, e.message))?;
    let new = json!({ "photos": [{ "id": ids[0], "width": 4, "height": 3 }] });
    let post = a.call("POST", "/v1/posts", Some(new)).await?["item_id"].as_i64().ok_or("no photo post")?;
    let seen = b.call("GET", &format!("/v1/posts/{post}"), None).await?;
    let link = seen["items"][0]["post"]["photos"][0]["url"].as_str().ok_or("no photo")?.to_owned();
    let http = rivet_client::http_builder().build().map_err(|e| e.to_string())?;
    let shown = http.get(&link).send().await.map_err(|e| e.to_string())?;
    if shown.status() != 200 || shown.bytes().await.map_err(|e| e.to_string())? != data {
        return Err("the photo can't be loaded".into());
    }
    a.call("DELETE", &format!("/v1/posts/{post}"), None).await?;
    for _ in 0..20 {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        if http.get(&link).send().await.is_ok_and(|r| r.status() == 404) {
            return Ok(());
        }
    }
    Err("the photo is still there after its post was deleted".into())
}

#[tokio::test]
#[ignore = "uses a deployed server"]
async fn the_deployed_server_works() {
    all_new().await;
    let (a, b) = (User::new("check_a").await, User::new("check_b").await);
    let result = use_it(&a, &b).await;
    a.delete().await;
    b.delete().await;
    assert_eq!(a.api.login(&a.key).await.unwrap_err().code, "no_account");
    result.unwrap();
}
