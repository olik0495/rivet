use crate::{Keypair, password::Derived};
use reqwest::{Method, Url, header::DATE};
use rivet_types::{
    api::{Challenge, ChallengeRequest, ErrorBody, Login, Me, PasswordLogin, Vault},
    signing::{self, HEADER_KEY, HEADER_NONCE, HEADER_SIGNATURE, HEADER_TIMESTAMP, NONCE_BYTES},
};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    sync::atomic::{AtomicI64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, thiserror::Error, Serialize)]
#[error("{message}")]
pub struct ClientError {
    /// The server's code, or `offline`, `timeout`, `bad_response`, `config`.
    pub code: String,
    pub message: String,
}

impl ClientError {
    pub fn new(code: &str, message: &str) -> Self {
        Self { code: code.into(), message: message.into() }
    }

    /// Whether showing saved content instead makes sense.
    pub fn is_temporary(&self) -> bool {
        matches!(
            self.code.as_str(),
            "offline" | "timeout" | "daily_limit" | "internal" | "bad_response" | "rate_limited"
        )
    }
}

/// Runs the slow password hashing away from the async threads.
pub async fn derive(username: &str, password: &str) -> Result<Derived, ClientError> {
    let (username, password) = (username.to_owned(), zeroize::Zeroizing::new(password.to_owned()));
    tokio::task::spawn_blocking(move || Derived::new(&username, &password))
        .await
        .map_err(|_| ClientError::new("password", "This device couldn't process the password."))?
}

pub struct Reply {
    pub status: u16,
    pub headers: reqwest::header::HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn parse<T: DeserializeOwned>(&self) -> Result<T, ClientError> {
        if (200..300).contains(&self.status) {
            return serde_json::from_slice(&self.body)
                .map_err(|_| ClientError::new("bad_response", "The server sent something unexpected."));
        }
        if let Ok(ErrorBody { code, message }) = serde_json::from_slice(&self.body) {
            return Err(ClientError { code, message });
        }
        // Cloudflare's own page when the 100,000 requests a day are used up.
        if String::from_utf8_lossy(&self.body).contains("1027") {
            return Err(ClientError::new(
                "daily_limit",
                "Rivet has reached today's free limit. It resets at midnight UTC.",
            ));
        }
        Err(ClientError::new("bad_response", "The server isn't answering properly. Please try again later."))
    }
}

/// An HTTP client with bundled root certificates, which behave the same on
/// every platform.
pub fn http_builder() -> reqwest::ClientBuilder {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    // `ring` is used because its alternative needs extra C tools for Android.
    #[allow(deprecated)]
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let builder = reqwest::Client::builder().user_agent(concat!("Rivet/", env!("CARGO_PKG_VERSION")));
    match rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions() {
        Ok(tls) => builder.tls_backend_preconfigured(tls.with_root_certificates(roots).with_no_client_auth()),
        Err(_) => builder.https_only(true),
    }
}

pub struct ApiClient {
    pub(crate) http: reqwest::Client,
    /// For live connections, which stay open and need HTTP/1.1.
    pub(crate) live: reqwest::Client,
    pub(crate) origin: Url,
    host: String,
    /// Seconds the server's clock is ahead of ours.
    clock_offset: AtomicI64,
}

impl ApiClient {
    /// Plain HTTP is only accepted when `allow_http` is set, which the app
    /// does in debug builds alone.
    pub fn new(origin: &str, allow_http: bool) -> Result<Self, ClientError> {
        let config = |m: &str| ClientError::new("config", m);
        let origin = Url::parse(origin).map_err(|_| config("The server address isn't valid."))?;
        if !(origin.scheme() == "https" || (allow_http && origin.scheme() == "http")) {
            return Err(config("The server address must start with https://"));
        }
        let host = match (origin.host_str(), origin.port()) {
            (Some(h), Some(p)) => format!("{h}:{p}"),
            (Some(h), None) => h.to_owned(),
            _ => return Err(config("The server address isn't valid.")),
        };
        let http = http_builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| config("The network couldn't be set up."))?;
        let live = http_builder()
            .http1_only()
            .connect_timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| config("The network couldn't be set up."))?;
        Ok(Self { http, live, origin, host, clock_offset: AtomicI64::new(0) })
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    /// The full address of a path, for programs outside this library.
    pub fn address(&self, path: &str) -> Result<String, ClientError> {
        self.origin.join(path).map(String::from).map_err(|_| ClientError::new("config", "Invalid request."))
    }

    pub fn now(&self) -> i64 {
        let local = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        local + self.clock_offset.load(Ordering::Relaxed)
    }

    pub fn nonce() -> Result<String, ClientError> {
        Self::nonce_of::<NONCE_BYTES>()
    }

    /// Random bytes nobody can guess, as text.
    pub fn nonce_of<const N: usize>() -> Result<String, ClientError> {
        let mut bytes = [0u8; N];
        getrandom::fill(&mut bytes).map_err(|_| ClientError::new("config", "This device has no secure randomness."))?;
        Ok(signing::encode(&bytes))
    }

    /// Sends one request exactly as given. Signed when a key is passed.
    pub async fn send_raw(
        &self,
        signer: Option<(&Keypair, i64, &str)>,
        method: &str,
        path: &str,
        body: Vec<u8>,
    ) -> Result<Reply, ClientError> {
        let url = self.origin.join(path).map_err(|_| ClientError::new("config", "Invalid request."))?;
        let verb = Method::from_bytes(method.as_bytes()).map_err(|_| ClientError::new("config", "Invalid request."))?;
        let signed_path = url.query().map_or_else(|| url.path().to_owned(), |q| format!("{}?{q}", url.path()));
        let mut request = self.http.request(verb, url);
        if let Some((key, timestamp, nonce)) = signer {
            let message = signing::request_message(method, &self.host, &signed_path, &body, timestamp, nonce);
            request = request
                .header(HEADER_KEY, key.public_key())
                .header(HEADER_TIMESTAMP, timestamp)
                .header(HEADER_NONCE, nonce)
                .header(HEADER_SIGNATURE, key.sign(&message));
        }
        if !body.is_empty() {
            request = request.header("content-type", "application/json").body(body);
        }
        let network = |e: reqwest::Error| {
            if e.is_timeout() {
                ClientError::new("timeout", "The server took too long to answer.")
            } else {
                ClientError::new("offline", "You're offline, or the server can't be reached.")
            }
        };
        let response = request.send().await.map_err(network)?;
        let (status, headers) = (response.status().as_u16(), response.headers().clone());
        Ok(Reply { status, headers, body: response.bytes().await.map_err(network)?.to_vec() })
    }

    /// Signs and sends a request. If this device's clock is wrong, it adopts
    /// the server's time and tries once more.
    pub async fn call<T: DeserializeOwned>(
        &self,
        key: &Keypair,
        method: &str,
        path: &str,
        body: Option<&impl Serialize>,
    ) -> Result<T, ClientError> {
        let body = match body {
            Some(b) => serde_json::to_vec(b).map_err(|_| ClientError::new("config", "Invalid request."))?,
            None => Vec::new(),
        };
        let reply = self.send_raw(Some((key, self.now(), &Self::nonce()?)), method, path, body.clone()).await?;
        match reply.parse() {
            Err(e) if e.code == "stale" && self.adopt_clock(&reply) => {
                self.send_raw(Some((key, self.now(), &Self::nonce()?)), method, path, body).await?.parse()
            }
            other => other,
        }
    }

    pub async fn get<T: DeserializeOwned>(&self, key: &Keypair, path: &str) -> Result<T, ClientError> {
        self.call(key, "GET", path, None::<&()>).await
    }

    fn adopt_clock(&self, reply: &Reply) -> bool {
        let date =
            reply.headers.get(DATE).and_then(|d| d.to_str().ok()).and_then(|d| httpdate::parse_http_date(d).ok());
        let Some(server) = date.and_then(|d| d.duration_since(UNIX_EPOCH).ok()) else { return false };
        let local = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        self.clock_offset.store(server.as_secs() as i64 - local, Ordering::Relaxed);
        true
    }

    /// Proves ownership of the key by signing a fresh challenge.
    pub async fn login(&self, key: &Keypair) -> Result<Me, ClientError> {
        let encode =
            |r: Result<Vec<u8>, serde_json::Error>| r.map_err(|_| ClientError::new("config", "Invalid request."));
        let public_key = key.public_key();
        let ask = encode(serde_json::to_vec(&ChallengeRequest { public_key: public_key.clone() }))?;
        let Challenge { challenge } = self.send_raw(None, "POST", "/v1/auth/challenge", ask).await?.parse()?;
        let signature = key.sign(&signing::login_message(&self.host, &challenge));
        let answer = encode(serde_json::to_vec(&Login { public_key, challenge, signature }))?;
        self.send_raw(None, "POST", "/v1/auth/login", answer).await?.parse()
    }

    /// Fetches the account's key with a username and password.
    pub async fn key_from_password(&self, username: &str, password: &str) -> Result<Keypair, ClientError> {
        let wrong = || ClientError::new("wrong_password", "Wrong username or password.");
        let name = rivet_types::validate::handle(username).map_err(|_| wrong())?;
        let derived = derive(&name, password).await?;
        let ask = serde_json::to_vec(&PasswordLogin { username: name, check: derived.check.clone() })
            .map_err(|_| ClientError::new("config", "Invalid request."))?;
        let Vault { vault } = self.send_raw(None, "POST", "/v1/auth/password", ask).await?.parse()?;
        derived.unlock(&vault)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_http_needs_permission() {
        assert!(ApiClient::new("http://example.org", false).is_err());
        assert!(ApiClient::new("http://10.0.2.2:8787", true).is_ok());
        assert!(ApiClient::new("https://example.org", false).is_ok());
        assert!(ApiClient::new("ftp://example.org", true).is_err());
    }
}
