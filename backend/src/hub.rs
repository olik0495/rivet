//! Live connections: who is online, and handing new messages to open apps.
//!
//! One Durable Object holds every connection. It sleeps while nothing happens,
//! so idle connections cost nothing on the free plan. It stores no data of its
//! own: messages are always saved in D1 first, and an app that was offline
//! reads them from there.
use crate::{
    auth::now,
    db::{Db, V},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use worker::{
    DurableObject, Env, Headers, Method, Request, RequestInit, Response, Result, State, WebSocket,
    WebSocketIncomingMessage, WebSocketPair, durable_object, js_sys, wasm_bindgen::JsCast, wasm_bindgen::JsValue,
    worker_sys::WebSocketRequestResponsePair,
};

/// Apps say "ping" every 50 seconds. Silence for this long means they are gone.
const SILENCE_SECONDS: i64 = 150;
const CHECK_EVERY_MS: i64 = 180_000;
const MAX_DEVICES: usize = 8;
const TYPING_SECONDS: i64 = 2;
/// Apps say very little. One that floods would use up everyone's free quota.
const MAX_SAID: u32 = 20;
const SAID_SECONDS: i64 = 10;

/// Kept with each connection, also while the object sleeps.
#[derive(Clone, Serialize, Deserialize)]
struct Who {
    key: String,
    id: i64,
    handle: String,
    show: bool,
    since: i64,
    typed: i64,
    /// What this connection said lately: how often, and since when.
    #[serde(default)]
    said: (u32, i64),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Order {
    /// Send each event to all open apps of a user.
    Push(Vec<(i64, Value)>),
    /// Tell `viewer` now if this user is online.
    Look { viewer: i64, id: i64, handle: String },
    /// The user changed whether others may see them online.
    Show { id: i64, handle: String, show: bool },
    /// Close all connections of a deleted account.
    Drop { id: i64 },
}

#[durable_object]
pub struct Hub {
    state: State,
    env: Env,
}

impl DurableObject for Hub {
    fn new(state: State, env: Env) -> Self {
        // Answered by Cloudflare itself, without waking this object.
        if let Ok(pair) = WebSocketRequestResponsePair::new("ping", "pong") {
            state.set_websocket_auto_response(&pair);
        }
        Self { state, env }
    }

    async fn fetch(&self, mut req: Request) -> Result<Response> {
        if req.method() == Method::Get {
            return self.welcome(&req).await;
        }
        match req.json().await? {
            Order::Push(events) => {
                for (id, event) in events {
                    self.send(id, &event);
                }
            }
            Order::Look { viewer, id, handle } => {
                if self.shown(id, "") {
                    self.send(viewer, &presence(&handle, true));
                }
            }
            Order::Show { id, handle, show } => {
                for (socket, who) in self.connections().into_iter().filter(|(_, w)| w.id == id) {
                    keep(&socket, &Who { show, ..who })?;
                }
                self.announce(id, &handle, "").await;
            }
            Order::Drop { id } => {
                for (socket, _) in self.connections().into_iter().filter(|(_, w)| w.id == id) {
                    let _ = socket.close(Some(4001), Some("account deleted"));
                }
            }
        }
        Response::ok("ok")
    }

    async fn websocket_message(&self, socket: WebSocket, message: WebSocketIncomingMessage) -> Result<()> {
        #[derive(Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum Said {
            /// Writing to this person.
            Typing(String),
            /// Messages up to this one have arrived.
            Got(i64),
        }
        let Some(mut who) = who(&socket) else { return Ok(()) };
        let (count, since) = who.said;
        who.said = if now() - since < SAID_SECONDS { (count + 1, since) } else { (1, now()) };
        let WebSocketIncomingMessage::String(text) = message else { return self.hang_up(&socket).await };
        if who.said.0 > MAX_SAID || text.len() > 100 {
            return self.hang_up(&socket).await;
        }
        keep(&socket, &who)?;
        let typing = match serde_json::from_str(&text) {
            Ok(Said::Typing(handle)) => handle,
            Ok(Said::Got(newest)) if (1..1 << 53).contains(&newest) => {
                if let Some(db) = self.db() {
                    let events = crate::chat::delivered(&db, who.id, &who.handle, newest).await;
                    events.unwrap_or_default().iter().for_each(|(id, event)| self.send(*id, event));
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        if now() - who.typed < TYPING_SECONDS {
            return Ok(());
        }
        keep(&socket, &Who { typed: now(), ..who.clone() })?;
        #[derive(Deserialize)]
        struct Peer {
            id: i64,
        }
        let sql = format!("SELECT u.id FROM users u WHERE u.handle = ?2 AND {}", crate::chat::friends("u.id"));
        let peer: Option<Peer> = match self.db() {
            Some(db) => db.first(&sql, &[V::I(who.id), V::S(&typing)]).await.ok().flatten(),
            None => None,
        };
        if let Some(peer) = peer {
            self.send(peer.id, &json!({ "type": "typing", "handle": who.handle }));
        }
        Ok(())
    }

    async fn websocket_close(&self, socket: WebSocket, _code: usize, _reason: String, _clean: bool) -> Result<()> {
        self.left(&socket).await;
        Ok(())
    }

    async fn websocket_error(&self, socket: WebSocket, _error: worker::Error) -> Result<()> {
        self.left(&socket).await;
        Ok(())
    }

    /// Notices apps that vanished without saying goodbye, like a phone that
    /// lost its signal.
    async fn alarm(&self) -> Result<Response> {
        for (socket, who) in self.connections() {
            let heard = self.last_ping(&socket).unwrap_or(0).max(who.since);
            if now() - heard > SILENCE_SECONDS {
                let _ = socket.close(Some(4000), Some("silent"));
                self.left(&socket).await;
            }
        }
        if !self.connections().is_empty() {
            self.state.storage().set_alarm(CHECK_EVERY_MS).await?;
        }
        Response::ok("ok")
    }
}

fn presence(handle: &str, online: bool) -> Value {
    json!({ "type": "presence", "handle": handle, "online": online })
}

fn who(socket: &WebSocket) -> Option<Who> {
    serde_json::from_str(&socket.deserialize_attachment::<String>().ok()??).ok()
}

fn keep(socket: &WebSocket, who: &Who) -> Result<()> {
    socket.serialize_attachment(serde_json::to_string(who)?)
}

impl Hub {
    fn db(&self) -> Option<Db> {
        self.env.d1("DB").ok().map(Db::new)
    }

    async fn welcome(&self, req: &Request) -> Result<Response> {
        let header = |name: &str| req.headers().get(name).ok().flatten().unwrap_or_default();
        let me = Who {
            key: format!("{}-{}", now(), js_sys::Math::random()),
            id: header("x-id").parse().unwrap_or(0),
            handle: header("x-handle"),
            show: header("x-show") == "1",
            since: now(),
            typed: 0,
            said: (0, 0),
        };
        let mut mine: Vec<_> = self.connections().into_iter().filter(|(_, w)| w.id == me.id).collect();
        mine.sort_by_key(|(_, w)| w.since);
        for (socket, _) in mine.iter().take((mine.len() + 1).saturating_sub(MAX_DEVICES)) {
            let _ = socket.close(Some(4002), Some("too many devices"));
        }
        let news = !self.shown(me.id, "");
        let pair = WebSocketPair::new()?;
        self.state.accept_web_socket(&pair.server);
        keep(&pair.server, &me)?;
        let _ = pair
            .server
            .send_with_str(json!({ "type": "hello", "online": self.friends_online(me.id).await }).to_string());
        if news {
            self.announce(me.id, &me.handle, "").await;
        }
        if self.state.storage().get_alarm().await?.is_none() {
            self.state.storage().set_alarm(CHECK_EVERY_MS).await?;
        }
        Response::from_websocket(pair.client)
    }

    fn connections(&self) -> Vec<(WebSocket, Who)> {
        let open = |socket: &WebSocket| socket.as_ref().ready_state() == 1;
        self.state.get_websockets().into_iter().filter(open).filter_map(|s| who(&s).map(|w| (s, w))).collect()
    }

    /// Whether others may see this user as online, not counting one connection.
    fn shown(&self, id: i64, except: &str) -> bool {
        self.connections().iter().any(|(_, w)| w.id == id && w.show && w.key != except)
    }

    fn send(&self, id: i64, event: &Value) {
        for (socket, _) in self.connections().iter().filter(|(_, w)| w.id == id) {
            let _ = socket.send_with_str(event.to_string());
        }
    }

    async fn hang_up(&self, socket: &WebSocket) -> Result<()> {
        let _ = socket.close(Some(4003), Some("too much"));
        self.left(socket).await;
        Ok(())
    }

    async fn left(&self, socket: &WebSocket) {
        if let Some(who) = who(socket)
            && who.show
            && !self.shown(who.id, &who.key)
        {
            self.announce(who.id, &who.handle, &who.key).await;
        }
    }

    /// Tells connected followers whether this user is online. Asks only about
    /// people who are connected, however many followers there are.
    async fn announce(&self, id: i64, handle: &str, except: &str) {
        #[derive(Deserialize)]
        struct Follower {
            id: i64,
        }
        let connected: BTreeSet<i64> =
            self.connections().iter().map(|(_, w)| w.id).filter(|other| *other != id).collect();
        let (Some(db), false) = (self.db(), connected.is_empty()) else { return };
        let sql = "SELECT f.follower_id AS id FROM json_each(?2) j \
                   CROSS JOIN follows f ON f.followee_id = ?1 AND f.follower_id = j.value \
                   JOIN users u ON u.id = ?1 AND u.status = 0";
        let list = json!(connected).to_string();
        let followers: Vec<Follower> = db.all(sql, &[V::I(id), V::S(&list)]).await.unwrap_or_default();
        // Looked up only now, because someone may have reconnected meanwhile.
        let event = presence(handle, self.shown(id, except));
        for follower in followers {
            self.send(follower.id, &event);
        }
    }

    async fn friends_online(&self, id: i64) -> Vec<String> {
        #[derive(Deserialize)]
        struct Friend {
            handle: String,
        }
        let shown: BTreeSet<i64> =
            self.connections().iter().filter(|(_, w)| w.show && w.id != id).map(|(_, w)| w.id).collect();
        let (Some(db), false) = (self.db(), shown.is_empty()) else { return vec![] };
        let sql = "SELECT u.handle FROM json_each(?2) j \
                   CROSS JOIN follows f ON f.follower_id = ?1 AND f.followee_id = j.value \
                   JOIN users u ON u.id = f.followee_id AND u.status = 0";
        let list = json!(shown).to_string();
        let friends: Vec<Friend> = db.all(sql, &[V::I(id), V::S(&list)]).await.unwrap_or_default();
        friends.into_iter().map(|f| f.handle).collect()
    }

    /// When Cloudflare last answered this app's "ping", in seconds. The Rust
    /// library has no function for this yet.
    fn last_ping(&self, socket: &WebSocket) -> Option<i64> {
        let state: &JsValue = self.state.as_raw().as_ref();
        let ask = js_sys::Reflect::get(state, &"getWebSocketAutoResponseTimestamp".into()).ok()?;
        let answer = ask.dyn_ref::<js_sys::Function>()?.call1(state, socket.as_ref().as_ref()).ok()?;
        answer.dyn_ref::<js_sys::Date>().map(|d| (d.get_time() / 1000.0) as i64)
    }
}

/// The one hub, as the rest of the server sees it. Live updates are a bonus:
/// when one fails, the change itself is already saved, so errors are ignored.
pub struct Live<'a>(pub &'a Env);

impl Live<'_> {
    async fn order(&self, order: Order) {
        let sent = async {
            let mut init = RequestInit::new();
            init.with_method(Method::Post).with_body(Some(JsValue::from_str(&serde_json::to_string(&order)?)));
            let request = Request::new_with_init("https://hub/", &init)?;
            self.0.durable_object("HUB")?.get_by_name("main")?.fetch_with_request(request).await
        };
        if let Err(error) = sent.await {
            worker::console_warn!("live update failed: {error}");
        }
    }

    pub async fn push(&self, events: Vec<(i64, Value)>) {
        self.order(Order::Push(events)).await;
    }

    pub async fn look(&self, viewer: i64, id: i64, handle: &str) {
        self.order(Order::Look { viewer, id, handle: handle.into() }).await;
    }

    pub async fn show(&self, id: i64, handle: &str, show: bool) {
        self.order(Order::Show { id, handle: handle.into(), show }).await;
    }

    pub async fn drop(&self, id: i64) {
        self.order(Order::Drop { id }).await;
    }

    /// Two people can no longer see each other.
    pub async fn part(&self, a: (i64, &str), b: (i64, &str)) {
        self.push(vec![(a.0, presence(b.1, false)), (b.0, presence(a.1, false))]).await;
    }

    /// Passes an app's connection on to the hub.
    pub async fn connect(&self, id: i64, handle: &str, show: bool) -> Result<Response> {
        let headers = Headers::new();
        for (name, value) in [
            ("upgrade", "websocket"),
            ("x-id", &id.to_string()),
            ("x-handle", handle),
            ("x-show", if show { "1" } else { "0" }),
        ] {
            headers.set(name, value)?;
        }
        let mut init = RequestInit::new();
        init.with_method(Method::Get).with_headers(headers);
        let request = Request::new_with_init("https://hub/", &init)?;
        self.0.durable_object("HUB")?.get_by_name("main")?.fetch_with_request(request).await
    }
}
