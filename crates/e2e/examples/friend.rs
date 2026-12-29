//! Plays the demo account Bruno for the Android test: follows someone,
//! answers their messages, and prints when they come and go. Each line typed
//! in is sent as a message.
//!   friend <api address> <handle>
#![allow(clippy::unwrap_used)]
use rivet_client::{ApiClient, Keypair, chat};
use rivet_types::api::Conversation;
use serde_json::{Value, json};
use std::time::Duration;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (api, them) = (ApiClient::new(&args[1], true).unwrap(), &args[2]);
    let me = Keypair::from_seed(&[2; 32]);
    let talk = format!("/v1/chats/{them}");
    let _: Value = api.call(&me, "PUT", &format!("/v1/users/{them}/follow"), None::<&()>).await.unwrap();
    let their_key = api.get::<Conversation>(&me, &talk).await.unwrap().public_key;
    let mut line = api.live(&me).await.unwrap();
    let (typed, mut typing) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || std::io::stdin().lines().map_while(Result::ok).all(|line| typed.send(line).is_ok()));
    println!("ready");
    let mut ping = tokio::time::interval(Duration::from_secs(40));
    loop {
        let text = tokio::select! {
            Some(words) = typing.recv() => {
                let body = chat::seal(&me, &their_key, &words).unwrap();
                let _: Value = api.call(&me, "POST", &talk, Some(&json!({ "body": body }))).await.unwrap();
                println!("sent");
                continue
            }
            text = line.next() => text.expect("the connection closed"),
            _ = ping.tick() => { line.say("ping").await; continue }
        };
        let event: Value = serde_json::from_str(&text).unwrap_or_default();
        if event["type"] == "presence" && event["handle"] == them.as_str() {
            println!("{}", if event["online"] == true { "online" } else { "offline" });
        }
        let message = &event["message"];
        if message["from"] == them.as_str() {
            // Stickers aren't text. They get no answer.
            let Some(said) = chat::open(&me, &their_key, false, message["body"].as_str().unwrap()) else { continue };
            line.say(&json!({ "typing": them }).to_string()).await;
            tokio::time::sleep(Duration::from_secs(2)).await;
            let body = chat::seal(&me, &their_key, &format!("You said: {said}")).unwrap();
            let _: Value = api.call(&me, "POST", &talk, Some(&json!({ "body": body }))).await.unwrap();
        }
    }
}
