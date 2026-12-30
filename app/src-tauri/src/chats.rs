//! Turns encrypted chat messages into text for the interface, and back. Saved
//! copies stay encrypted: only what's on screen is ever readable.
use crate::{Res, State, requests::Read};
use rivet_client::{ClientError, Keypair, chat, sticker::Sticker};
use rivet_types::api::{Conversation, Message, NewMessage};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Mutex};

/// The public keys of people the user chats with, by handle.
#[derive(Default)]
pub struct Peers(Mutex<HashMap<String, String>>);

impl Peers {
    fn learn(&self, handle: &str, public_key: &str) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(handle.to_owned(), public_key.to_owned());
    }
    fn get(&self, handle: &str) -> Option<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).get(handle).cloned()
    }
    pub fn clear(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// A message with the one it answers, if any.
fn shown(key: &Keypair, peer: &str, public_key: &str, message: &Value) -> Value {
    let mut out = opened(key, peer, public_key, message);
    if message["reply"].is_object() {
        out["reply"] = opened(key, peer, public_key, &message["reply"]);
        out["reply"]["gone"] = json!(message["reply"]["body"].is_null());
    }
    if message["story"].is_i64() {
        out["story"] = message["story"].clone();
    }
    out
}

/// A message is text or a sticker. Both are null when it can't be read.
fn opened(key: &Keypair, peer: &str, public_key: &str, message: &Value) -> Value {
    let mine = message["from"].as_str() != Some(peer);
    let body = message["body"].as_str().unwrap_or_default();
    let text = chat::open(key, public_key, mine, body);
    let sticker = match text {
        Some(_) => None,
        None => Sticker::from_message(key, public_key, mine, body).map(|s| s.to_string()),
    };
    json!({ "id": message["id"], "mine": mine, "text": text, "sticker": sticker, "created_at": message["created_at"] })
}

/// Reads the messages in one chat or one row of the chat list.
fn unlock(state: &State, key: &Keypair, entry: &mut Value) {
    let (Some(peer), Some(public_key)) = (
        entry["user"]["handle"].as_str().map(str::to_owned),
        entry.as_object_mut().and_then(|e| e.remove("public_key")).and_then(|k| k.as_str().map(str::to_owned)),
    ) else {
        return;
    };
    state.peers.learn(&peer, &public_key);
    for field in ["last", "message"] {
        if entry[field].is_object() {
            entry[field] = shown(key, &peer, &public_key, &entry[field]);
        }
    }
    if let Some(items) = entry.get_mut("items").and_then(Value::as_array_mut) {
        for item in items {
            *item = shown(key, &peer, &public_key, item);
        }
    }
}

pub fn read_answer(state: &State, key: &Keypair, request: &Read, data: &mut Value) {
    match request {
        Read::Chat { .. } => unlock(state, key, data),
        Read::Chats => {
            for entry in data["items"].as_array_mut().into_iter().flatten() {
                unlock(state, key, entry);
            }
        }
        Read::Stickers => {
            for entry in data["items"].as_array_mut().into_iter().flatten() {
                let saved = entry["body"].as_str().and_then(|body| Sticker::from_collection(key, body));
                *entry = json!(saved.map(|s| s.to_string()));
            }
        }
        _ => {}
    }
}

pub fn read_event(state: &State, key: &Keypair, event: &mut Value) {
    if event["type"] == "message" {
        unlock(state, key, event);
    }
}

#[tauri::command]
pub async fn send_message(
    state: tauri::State<'_, State>,
    handle: String,
    text: Option<String>,
    sticker: Option<String>,
    reply_to: Option<i64>,
    story: Option<i64>,
) -> Res<Value> {
    let key = state.key().await?;
    let handle = rivet_types::validate::handle(&handle).map_err(|m| ClientError::new("invalid", m))?;
    let path = format!("/v1/chats/{handle}");
    let public_key = match state.peers.get(&handle) {
        Some(known) => known,
        None => {
            let talk: Conversation = state.api.get(&key, &path).await?;
            state.peers.learn(&handle, &talk.public_key);
            talk.public_key
        }
    };
    let new = match sticker {
        Some(reference) => {
            let sticker =
                Sticker::parse(&reference).ok_or_else(|| ClientError::new("invalid", "That sticker can't be used."))?;
            NewMessage { body: sticker.seal(&key, &public_key)?, sticker: Some(sticker.id), reply_to, story }
        }
        None => {
            let body = chat::seal(&key, &public_key, &text.unwrap_or_default())?;
            NewMessage { body, sticker: None, reply_to, story }
        }
    };
    let sent: Message = state.api.call(&key, "POST", &path, Some(&new)).await?;
    Ok(shown(&key, &handle, &public_key, &json!(sent)))
}
