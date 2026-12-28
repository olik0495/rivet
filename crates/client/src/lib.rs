//! Everything the app needs to talk to a Rivet server.
mod api;
pub mod keyfile;
mod keys;

pub use api::{ApiClient, ClientError, Reply};
pub use keys::Keypair;
