//! The live connection: one WebSocket on which the server says who is online
//! and hands over new messages.
use crate::{ApiClient, ClientError, Keypair};
use futures_util::{SinkExt, StreamExt};
use rivet_types::signing::{self, HEADER_KEY, HEADER_NONCE, HEADER_SIGNATURE, HEADER_TIMESTAMP};
use std::time::Duration;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message, protocol::Role, protocol::WebSocketConfig},
};

const PATH: &str = "/v1/live";

pub struct Live(WebSocketStream<reqwest::Upgraded>);

impl ApiClient {
    /// Opens the live connection, signed like any other request.
    pub async fn live(&self, key: &Keypair) -> Result<Live, ClientError> {
        let offline = || ClientError::new("offline", "You're offline, or the server can't be reached.");
        let url = self.origin.join(PATH).map_err(|_| ClientError::new("config", "Invalid request."))?;
        let (timestamp, nonce) = (self.now(), Self::nonce()?);
        let message = signing::request_message("GET", self.host(), PATH, b"", timestamp, &nonce);
        let request = self
            .live
            .get(url)
            .header("connection", "Upgrade")
            .header("upgrade", "websocket")
            .header("sec-websocket-version", "13")
            .header("sec-websocket-key", signing::websocket_key(&nonce))
            .header(HEADER_KEY, key.public_key())
            .header(HEADER_TIMESTAMP, timestamp)
            .header(HEADER_NONCE, &nonce)
            .header(HEADER_SIGNATURE, key.sign(&message));
        let opening = async {
            let response = request.send().await.map_err(|_| offline())?;
            if response.status().as_u16() != 101 {
                let (status, headers) = (response.status().as_u16(), response.headers().clone());
                let body = response.bytes().await.map_err(|_| offline())?.to_vec();
                return match (crate::Reply { status, headers, body }).parse::<()>() {
                    Err(error) => Err(error),
                    Ok(()) => Err(ClientError::new("bad_response", "The server sent something unexpected.")),
                };
            }
            response.upgrade().await.map_err(|_| offline())
        };
        let socket = tokio::time::timeout(Duration::from_secs(15), opening)
            .await
            .map_err(|_| ClientError::new("timeout", "The server took too long to answer."))??;
        let limits = WebSocketConfig::default().max_message_size(Some(256 * 1024)).max_frame_size(Some(256 * 1024));
        Ok(Live(WebSocketStream::from_raw_socket(socket, Role::Client, Some(limits)).await))
    }
}

impl Live {
    /// The next thing the server says, or nothing once the connection is gone.
    pub async fn next(&mut self) -> Option<String> {
        loop {
            match self.0.next().await?.ok()? {
                Message::Text(text) => return Some(text.as_str().to_owned()),
                Message::Close(_) => return None,
                _ => {}
            }
        }
    }

    /// False when the connection is gone.
    pub async fn say(&mut self, text: &str) -> bool {
        self.0.send(Message::text(text)).await.is_ok()
    }

    pub async fn close(mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(2), self.0.close(None)).await;
    }
}
