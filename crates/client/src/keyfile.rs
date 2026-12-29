//! Passphrase-encrypted key backups (Argon2id + XChaCha20-Poly1305).
use crate::Keypair;
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::Aead, aead::Payload};
use rivet_types::signing;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub const MIN_PASSPHRASE: usize = 10;
const FORMAT: &str = "rivet-key-v1";
const MEMORY_KIB: u32 = 64 * 1024;
const PASSES: u32 = 3;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum KeyfileError {
    #[error("Use a passphrase of at least 10 characters.")]
    WeakPassphrase,
    #[error("That isn't a Rivet key backup.")]
    NotABackup,
    #[error("Wrong passphrase, or the backup is damaged.")]
    WrongPassphrase,
    #[error("The backup couldn't be created on this device.")]
    Failed,
}

#[derive(Serialize, Deserialize)]
struct Backup {
    format: String,
    handle: String,
    public_key: String,
    salt: String,
    nonce: String,
    ciphertext: String,
}

pub(crate) fn derive<const N: usize>(passphrase: &str, salt: &[u8]) -> Result<Zeroizing<[u8; N]>, KeyfileError> {
    let params = Params::new(MEMORY_KIB, PASSES, 1, Some(N)).map_err(|_| KeyfileError::Failed)?;
    let mut key = Zeroizing::new([0u8; N]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), salt, key.as_mut_slice())
        .map_err(|_| KeyfileError::Failed)?;
    Ok(key)
}

fn cipher(passphrase: &str, salt: &[u8]) -> Result<XChaCha20Poly1305, KeyfileError> {
    let key = derive::<32>(passphrase, salt)?;
    XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(|_| KeyfileError::Failed)
}

/// The readable fields are authenticated too, so they can't be swapped.
fn context(handle: &str, public_key: &str) -> String {
    format!("{FORMAT}\n{handle}\n{public_key}")
}

pub fn export(keypair: &Keypair, handle: &str, passphrase: &str) -> Result<String, KeyfileError> {
    if passphrase.chars().count() < MIN_PASSPHRASE {
        return Err(KeyfileError::WeakPassphrase);
    }
    let (mut salt, mut nonce) = ([0u8; 16], [0u8; 24]);
    getrandom::fill(&mut salt).and_then(|()| getrandom::fill(&mut nonce)).map_err(|_| KeyfileError::Failed)?;
    let public_key = keypair.public_key();
    let aad = context(handle, &public_key);
    let ciphertext = cipher(passphrase, &salt)?
        .encrypt(&nonce.into(), Payload { msg: keypair.seed().as_slice(), aad: aad.as_bytes() })
        .map_err(|_| KeyfileError::Failed)?;
    serde_json::to_string_pretty(&Backup {
        format: FORMAT.into(),
        handle: handle.into(),
        public_key,
        salt: signing::encode(&salt),
        nonce: signing::encode(&nonce),
        ciphertext: signing::encode(&ciphertext),
    })
    .map_err(|_| KeyfileError::Failed)
}

pub fn import(text: &str, passphrase: &str) -> Result<Keypair, KeyfileError> {
    if text.len() > 4096 {
        return Err(KeyfileError::NotABackup);
    }
    let backup: Backup = serde_json::from_str(text.trim()).map_err(|_| KeyfileError::NotABackup)?;
    if backup.format != FORMAT {
        return Err(KeyfileError::NotABackup);
    }
    let salt = signing::decode::<16>(&backup.salt).ok_or(KeyfileError::NotABackup)?;
    let nonce = signing::decode::<24>(&backup.nonce).ok_or(KeyfileError::NotABackup)?;
    let ciphertext = signing::decode::<48>(&backup.ciphertext).ok_or(KeyfileError::NotABackup)?;
    let aad = context(&backup.handle, &backup.public_key);
    let seed = Zeroizing::new(
        cipher(passphrase, &salt)?
            .decrypt(&nonce.into(), Payload { msg: &ciphertext, aad: aad.as_bytes() })
            .map_err(|_| KeyfileError::WrongPassphrase)?,
    );
    let seed: Zeroizing<[u8; 32]> = Zeroizing::new(seed.as_slice().try_into().map_err(|_| KeyfileError::NotABackup)?);
    let keypair = Keypair::from_seed(&seed);
    if keypair.public_key() == backup.public_key { Ok(keypair) } else { Err(KeyfileError::NotABackup) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_tampering() -> Result<(), KeyfileError> {
        let key = Keypair::from_seed(&[9; 32]);
        let text = export(&key, "ada", "correct horse")?;
        assert!(!text.contains(&signing::encode(&[9; 32])), "the private key must not be readable");
        assert_eq!(import(&text, "correct horse")?.public_key(), key.public_key());
        assert_eq!(import(&text, "wrong horse!!").err(), Some(KeyfileError::WrongPassphrase));
        assert_eq!(
            import(&text.replace("\"ada\"", "\"eve\""), "correct horse").err(),
            Some(KeyfileError::WrongPassphrase)
        );
        assert_eq!(import("{}", "correct horse").err(), Some(KeyfileError::NotABackup));
        assert_eq!(export(&key, "ada", "short").err(), Some(KeyfileError::WeakPassphrase));
        Ok(())
    }
}
