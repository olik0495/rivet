//! Rivet API. Every route is listed in [`route`].
mod activity;
mod auth;
mod chat;
mod db;
mod error;
mod feeds;
mod hub;
mod notify;
mod posts;
mod safety;
mod stickers;
mod storage;
mod stories;
mod uploads;
mod users;

use auth::{Incoming, Viewer};
use db::Db;
use error::{ApiError, Res};
use rivet_types::api::{Challenge, ChallengeRequest, Done, Login, PasswordLogin, ResolveReport, Seen, Switch};
use serde::Serialize;
use worker::{Context, Env, Method, Request, Response, ScheduleContext, ScheduledEvent, console_error, event};

#[event(fetch)]
async fn fetch(mut req: Request, env: Env, ctx: Context) -> worker::Result<Response> {
    let db = Db::new(env.d1("DB")?);
    let mut response = match route(&mut req, &env, &db).await {
        Ok(response) => response,
        Err(error) => error.into_response()?,
    };
    if response.status_code() == 101 {
        return Ok(response); // an open live connection
    }
    // What was just deleted leaves the storage too, without making anyone wait.
    if response.status_code() == 200 && may_free_files(&req) {
        let d1 = env.d1("DB")?;
        let env = env.clone();
        ctx.wait_until(async move {
            // What fails here is tried again every hour.
            let _ = uploads::sweep(&env, &Db::new(d1), 12).await;
        });
    }
    let headers = response.headers_mut();
    headers.set("cache-control", "no-store")?;
    headers.set("x-content-type-options", "nosniff")?;
    // Local development and tests use these to watch the free-tier budget.
    if env.var("SHOW_COSTS").is_ok_and(|v| v.to_string() == "1") {
        headers.set("x-rows-read", &db.rows_read.get().to_string())?;
        headers.set("x-rows-written", &db.rows_written.get().to_string())?;
    }
    Ok(response)
}

/// Whether this request may have removed a post, a banner or an account.
fn may_free_files(req: &Request) -> bool {
    let path = req.path();
    let path: Vec<&str> = path.trim_matches('/').split('/').collect();
    match req.method() {
        Method::Delete => {
            matches!(
                path[..],
                ["v1", "posts" | "stories", _] | ["v1", "me"] | ["v1", "me", "banner"] | ["v1", "admin", ..]
            )
        }
        Method::Put => path == ["v1", "me", "banner"],
        Method::Post => path.starts_with(&["v1", "admin"]),
        _ => false,
    }
}

const HOURLY: &str = "47 * * * *";

/// Runs once a day, so that sign-up fingerprints and used codes don't stay
/// longer than the privacy page says, even when nobody uses the app.
#[event(scheduled)]
async fn cleanup(event: ScheduledEvent, env: Env, _ctx: ScheduleContext) {
    let cleaned = match env.d1("DB") {
        Ok(d1) => {
            let db = Db::new(d1);
            // `Storage` stops in time; the rest is done an hour later.
            let expired = stories::clean_up(&db).await.is_ok();
            let swept = uploads::sweep(&env, &db, 20).await.is_ok();
            if event.cron() == HOURLY {
                return;
            }
            // One that fails must not stop the others.
            let results = [
                auth::forget_expired(&db).await.is_ok(),
                users::seal_old_vaults(&env, &db).await.is_ok(),
                stickers::clean_up(&db).await.is_ok(),
                activity::clean_up(&db).await.is_ok(),
                swept && expired,
            ];
            results.iter().all(|ok| *ok)
        }
        Err(_) => false,
    };
    if !cleaned {
        console_error!("internal error: the daily cleanup failed");
    }
}

fn json<T: Serialize>(value: T) -> Res<Response> {
    Ok(Response::from_json(&value)?)
}

fn done(_: ()) -> Res<Response> {
    json(Done { ok: true })
}

fn id(text: &str) -> Res<i64> {
    match text.parse::<i64>() {
        Ok(n) if (1..1 << 53).contains(&n) => Ok(n),
        _ => Err(ApiError::not_found()),
    }
}

async fn brake(env: &Env, limiter: &str, who: &str) -> Res<()> {
    match env.rate_limiter(limiter) {
        Ok(limiter) if !limiter.limit(who.to_owned()).await?.success => {
            Err(ApiError::new(429, "rate_limited", "Too many requests. Please slow down for a minute."))
        }
        _ => Ok(()),
    }
}

async fn route(req: &mut Request, env: &Env, db: &Db) -> Res<Response> {
    let incoming = Incoming::read(req).await?;
    let path: Vec<&str> = incoming.path.split('/').collect();
    let method = incoming.method.as_str();

    // A quick, approximate brake per address. The strict limits are in D1.
    brake(env, "IP_LIMITER", &incoming.network).await?;
    if (method, path.as_slice()) == ("GET", &["health"]) {
        return json(serde_json::json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }));
    }

    // Routes that work without an account.
    match (method, path.as_slice()) {
        ("POST", ["v1", "auth", "challenge"]) => {
            let request: ChallengeRequest = incoming.json()?;
            return json(Challenge { challenge: auth::new_challenge(env, &request.public_key)? });
        }
        ("POST", ["v1", "auth", "login"]) => {
            let login: Login = incoming.json()?;
            let viewer = auth::login(env, db, &incoming.host, &login).await?;
            return json(users::me(db, &viewer).await?);
        }
        ("POST", ["v1", "auth", "password"]) => {
            let login: PasswordLogin = incoming.json()?;
            return json(users::password_login(env, db, &incoming, &login).await?);
        }
        ("POST", ["v1", "news"]) => return json(notify::news(env, db, &incoming.json()?).await?),
        ("POST", ["v1", "signup"]) => {
            let signed = auth::verify_request(req, &incoming)?;
            return json(users::signup(env, db, &incoming, &signed).await?);
        }
        _ => {}
    }

    let signed = auth::verify_request(req, &incoming)?;
    // The same per account, for someone who spreads requests over addresses.
    brake(env, "KEY_LIMITER", &signed.public_key).await?;
    let me = Viewer::from_request(env, db, &incoming, signed).await?;
    if (method, path.as_slice()) == ("GET", &["v1", "live"]) {
        if req.headers().get("upgrade")?.is_none_or(|u| !u.eq_ignore_ascii_case("websocket")) {
            return Err(ApiError::new(426, "upgrade", "This address is for live connections."));
        }
        return Ok(hub::Live(env).connect(me.id, &me.handle, me.show_online).await?);
    }
    let response = signed_in(&incoming, method, &path, env, db, &me).await?;
    if me.has_unused_code() {
        // A successful change must have used up its single-use code.
        return Err(ApiError::internal("a change skipped commit()"));
    }
    Ok(response)
}

async fn signed_in(incoming: &Incoming, method: &str, path: &[&str], env: &Env, db: &Db, me: &Viewer) -> Res<Response> {
    let on = method == "PUT";
    let query = incoming.param("q").unwrap_or_default();
    match (method, path) {
        ("GET", ["v1", "me"]) => json(users::me(db, me).await?),
        ("PUT", ["v1", "me"]) => json(users::edit(db, me, incoming.json()?).await?),
        ("DELETE", ["v1", "me"]) => done(users::delete(env, db, me, incoming.json()?).await?),
        ("PUT", ["v1", "me", "password"]) => done(users::set_password(env, db, me, incoming.json()?).await?),
        ("PUT", ["v1", "me", "username"]) => json(users::accept_username(env, db, me, incoming.json()?).await?),
        ("DELETE", ["v1", "me", "username"]) => done(users::decline_username(db, me).await?),
        ("PUT", ["v1", "me", "online"]) => {
            let Switch { on } = incoming.json()?;
            done(users::set_show_online(env, db, me, on).await?)
        }
        ("PUT", ["v1", "me", "following"]) => {
            let Switch { on } = incoming.json()?;
            done(users::set_show_following(db, me, on).await?)
        }
        ("PUT", ["v1", "me", "picture"]) => json(users::set_picture(db, me, incoming.json()?).await?),
        ("DELETE", ["v1", "me", "picture"]) => done(users::remove_picture(db, me).await?),
        ("PUT", ["v1", "me", "banner"]) => done(users::set_banner(db, me, incoming.json()?).await?),
        ("DELETE", ["v1", "me", "banner"]) => done(users::remove_banner(db, me).await?),
        ("GET", ["v1", "pictures", picture]) => json(users::picture(db, me, id(picture)?).await?),
        ("PUT" | "DELETE", ["v1", "me", "notify"]) => done(notify::set(env, db, me, &incoming.json()?, on).await?),

        ("GET", ["v1", "friends"]) => json(chat::friend_list(db, me, incoming.cursor()?).await?),
        ("GET", ["v1", "chats"]) => json(chat::list(env, db, me).await?),
        ("GET", ["v1", "chats", handle]) => json(chat::open(db, me, handle, incoming.cursor()?).await?),
        ("POST", ["v1", "chats", handle]) => json(chat::send(env, db, me, handle, incoming.json()?).await?),
        ("PUT", ["v1", "chats", handle, "read"]) => {
            let Seen { last } = incoming.json()?;
            done(chat::read(env, db, me, handle, last).await?)
        }
        ("DELETE", ["v1", "messages", message]) => done(chat::unsend(env, db, me, id(message)?).await?),
        ("GET", ["v1", "stickers"]) => json(stickers::list(db, me).await?),
        ("POST", ["v1", "stickers"]) => done(stickers::create(db, me, incoming.json()?).await?),
        ("GET", ["v1", "stickers", sticker]) => json(stickers::data(db, sticker).await?),
        ("PUT", ["v1", "stickers", sticker, "saved"]) => done(stickers::save(db, me, sticker, incoming.json()?).await?),
        ("DELETE", ["v1", "stickers", sticker, "saved"]) => done(stickers::forget(db, me, sticker).await?),
        ("GET", ["v1", "blocks"]) => json(users::blocks(db, me, incoming.cursor()?).await?),

        ("GET", ["v1", "feed", "home"]) => json(feeds::home(db, me, incoming.cursor()?).await?),
        ("GET", ["v1", "feed", "recent"]) => json(feeds::explore_recent(db, me, incoming.cursor()?).await?),
        ("GET", ["v1", "feed", "popular"]) => json(feeds::explore_popular(db, me, incoming.cursor()?).await?),
        ("GET", ["v1", "feed", "clips"]) => json(feeds::clips(db, me, incoming.cursor()?).await?),

        ("GET", ["v1", "search", "posts"]) => json(feeds::search(db, me, query, incoming.cursor()?).await?),
        ("GET", ["v1", "search", "users"]) => json(users::search(db, me, query).await?),

        ("GET", ["v1", "users", handle]) => json(users::profile(db, me, handle).await?.1),
        ("GET", ["v1", "users", handle, "posts"]) => {
            let (user, _) = users::profile(db, me, handle).await?;
            let tab = incoming.param("tab").unwrap_or("posts");
            json(feeds::profile(db, me, user, tab, incoming.cursor()?).await?)
        }
        ("GET", ["v1", "users", handle, "followers"]) => {
            json(users::list(db, me, handle, users::List::Followers, incoming.cursor()?).await?)
        }
        ("GET", ["v1", "users", handle, "following"]) => {
            json(users::list(db, me, handle, users::List::Following, incoming.cursor()?).await?)
        }
        ("PUT" | "DELETE", ["v1", "users", handle, "follow"]) => json(users::follow(env, db, me, handle, on).await?),
        ("PUT" | "DELETE", ["v1", "users", handle, "block"]) => json(users::block(env, db, me, handle, on).await?),

        ("POST", ["v1", "uploads"]) => json(uploads::permit(env, db, me, incoming.json()?).await?),
        ("POST", ["v1", "posts"]) => json(posts::create(env, db, me, incoming.json()?).await?),
        ("GET", ["v1", "posts", post]) => json(feeds::thread(db, me, id(post)?).await?),
        ("DELETE", ["v1", "posts", post]) => done(posts::delete(db, me, id(post)?).await?),
        ("GET", ["v1", "posts", post, "conversation"]) => {
            json(feeds::conversation(db, me, id(post)?, incoming.cursor()?).await?)
        }
        ("GET", ["v1", "posts", post, "replies"]) => json(feeds::replies(db, me, id(post)?, incoming.cursor()?).await?),
        ("PUT" | "DELETE", ["v1", "posts", post, "like"]) => json(posts::like(env, db, me, id(post)?, on).await?),
        ("PUT" | "DELETE", ["v1", "posts", post, "repost"]) => json(posts::repost(env, db, me, id(post)?, on).await?),

        ("GET", ["v1", "activity"]) => json(activity::list(db, me, incoming.cursor()?).await?),
        ("GET", ["v1", "activity", "unseen"]) => json(activity::unseen(db, me).await?),
        ("PUT", ["v1", "activity"]) => {
            let Seen { last } = incoming.json()?;
            done(activity::see(env, db, me, last).await?)
        }

        ("GET", ["v1", "stories"]) => json(stories::list(db, me).await?),
        ("GET", ["v1", "users", handle, "stories"]) => json(stories::of(db, me, handle).await?),
        ("POST", ["v1", "stories"]) => done(stories::create(db, me, incoming.json()?).await?),
        ("PUT", ["v1", "stories", "seen"]) => done(stories::seen(db, me, &incoming.json()?).await?),
        ("DELETE", ["v1", "stories", story]) => done(stories::delete(db, me, id(story)?).await?),
        ("GET", ["v1", "stories", story, "viewers"]) => {
            json(stories::viewers(db, me, id(story)?, incoming.cursor()?).await?)
        }

        ("POST", ["v1", "reports"]) => done(safety::report(db, me, incoming.json()?).await?),
        ("GET", ["v1", "admin", "reports"]) => json(safety::open_reports(db, me, incoming.cursor()?).await?),
        ("POST", ["v1", "admin", "reports", report]) => {
            let ResolveReport { action } = incoming.json()?;
            done(safety::resolve(db, me, id(report)?, action).await?)
        }
        ("DELETE", ["v1", "admin", "posts", post]) => done(safety::remove_post(db, me, id(post)?).await?),
        ("DELETE", ["v1", "admin", "stories", story]) => done(safety::remove_story(db, me, id(story)?).await?),
        ("PUT" | "DELETE", ["v1", "admin", "users", handle, "suspended"]) => {
            done(safety::set_suspended(db, me, handle, on).await?)
        }
        ("PUT" | "DELETE", ["v1", "admin", "users", handle, "username"]) => {
            let new = if on { Some(incoming.json()?) } else { None };
            done(safety::suggest_username(env, db, me, handle, new).await?)
        }
        ("DELETE", ["v1", "admin", "users", handle, "picture"]) => done(safety::remove_picture(db, me, handle).await?),
        ("DELETE", ["v1", "admin", "users", handle, "banner"]) => done(safety::remove_banner(db, me, handle).await?),
        _ => Err(ApiError::not_found()),
    }
}
