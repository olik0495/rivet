//! Keeps the live connection open while the app is in use, and passes what
//! comes in to the interface.
use crate::{Res, State, chats};
use rivet_client::{ClientError, Keypair};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, async_runtime::JoinHandle, ipc::Channel};
use tokio::sync::{Mutex, mpsc};

/// The server treats 150 quiet seconds as gone.
const PING: Duration = Duration::from_secs(50);
const SILENCE: Duration = Duration::from_secs(75);
const LONGEST_WAIT: u64 = 120;
/// Messages often come in groups. One "got it" covers all of them.
const GATHER: Duration = Duration::from_millis(1200);

struct Running {
    task: JoinHandle<()>,
    say: mpsc::Sender<String>,
}

#[derive(Default)]
pub struct Line(Mutex<Option<Running>>);

impl Line {
    /// Goes offline. Waits briefly, so the server hears a proper goodbye.
    pub async fn stop(&self) {
        if let Some(Running { mut task, say }) = self.0.lock().await.take() {
            drop(say); // the loop ends once nobody can talk through it
            if tokio::time::timeout(Duration::from_secs(1), &mut task).await.is_err() {
                task.abort();
            }
        }
    }
}

/// Opens the live connection, or replaces the one that's there.
#[tauri::command]
pub async fn live_start(app: AppHandle, events: Channel<Value>) -> Res<()> {
    let state = app.state::<State>();
    let key = state.key().await?;
    state.line.stop().await;
    let (say, hear) = mpsc::channel(8);
    let task = tauri::async_runtime::spawn(keep_open(app.clone(), key, events, hear));
    *state.line.0.lock().await = Some(Running { task, say });
    Ok(())
}

#[tauri::command]
pub async fn live_stop(state: tauri::State<'_, State>) -> Res<()> {
    state.line.stop().await;
    Ok(())
}

/// Shows the other person that a message is on its way.
#[tauri::command]
pub async fn typing(state: tauri::State<'_, State>, handle: String) -> Res<()> {
    if let Some(line) = &*state.line.0.lock().await {
        let _ = line.say.try_send(json!({ "typing": handle }).to_string());
    }
    Ok(())
}

async fn keep_open(app: AppHandle, key: Keypair, events: Channel<Value>, mut hear: mpsc::Receiver<String>) {
    let state = app.state::<State>();
    let tell = |event: Value| events.send(event).is_ok();
    let mut wait = 1;
    loop {
        let started = Instant::now();
        let ended = match state.api.live(&key).await {
            Ok(mut line) => {
                let mut heard = Instant::now();
                // The newest message that arrived, and when to say so.
                let mut got: Option<(i64, tokio::time::Instant)> = None;
                let mut tick = tokio::time::interval_at((heard + PING).into(), PING);
                loop {
                    tokio::select! {
                        event = line.next() => match event {
                            None => break None,
                            Some(text) => {
                                heard = Instant::now();
                                let Ok(mut event) = serde_json::from_str::<Value>(&text) else { continue };
                                chats::read_event(&state, &key, &mut event);
                                if let (Some(id), Some(false)) = (event["message"]["id"].as_i64(), event["message"]["mine"].as_bool()) {
                                    let due = got.map_or_else(|| tokio::time::Instant::now() + GATHER, |(_, due)| due);
                                    got = Some((id, due));
                                }
                                if !tell(event) {
                                    line.close().await;
                                    return;
                                }
                            }
                        },
                        said = hear.recv() => match said {
                            Some(text) => if !line.say(&text).await { break None },
                            None => { line.close().await; return }
                        },
                        () = async { match got {
                            Some((_, due)) => tokio::time::sleep_until(due).await,
                            None => std::future::pending().await,
                        } } => {
                            let Some((id, _)) = got.take() else { continue };
                            if !line.say(&json!({ "got": id }).to_string()).await { break None }
                        }
                        _ = tick.tick() => {
                            if heard.elapsed() > SILENCE || !line.say("ping").await { break None }
                        }
                    }
                }
            }
            Err(error) => Some(error),
        };
        if !tell(json!({ "type": "offline" })) {
            return;
        }
        if started.elapsed() > Duration::from_secs(60) {
            wait = 1;
        }
        wait = match ended.as_ref().map(|e: &ClientError| e.code.as_str()) {
            Some("no_account") => return,
            Some("daily_limit") => LONGEST_WAIT * 5,
            // An ordinary request adopts the server's clock when ours is wrong.
            Some("stale") => {
                let _ = state.api.get::<Value>(&key, "/v1/me").await;
                (wait * 2).min(LONGEST_WAIT)
            }
            _ => (wait * 2).min(LONGEST_WAIT),
        };
        // Not everyone should come back in the same second.
        let spread = u64::from(key.public_key().bytes().next().unwrap_or(0)) * 7;
        let pause = tokio::time::sleep(Duration::from_millis(wait * 1000 + spread));
        tokio::pin!(pause);
        loop {
            tokio::select! {
                () = &mut pause => break,
                said = hear.recv() => if said.is_none() { return },
            }
        }
    }
}
