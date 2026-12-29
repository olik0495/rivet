//! Username and password login on top of account keys.
//!
//! Argon2id turns the password into two independent values. One unlocks the
//! account's key, which the server only stores locked. The other proves to the
//! server that the password was right. The password itself never leaves the
//! device.
use crate::{ClientError, Keypair, keyfile};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::Aead, aead::Payload};
use rivet_types::{api::PasswordLock, signing, validate};
use zeroize::Zeroizing;

pub const MIN_PASSWORD: usize = 8;
const FORMAT: &str = "rivet-password-v1";
const NONCE: usize = 24;

fn failed() -> ClientError {
    ClientError::new("password", "This device couldn't process the password.")
}

/// The rules for new passwords. The server can't check these.
pub fn check_new(username: &str, password: &str) -> Result<(), ClientError> {
    if password.chars().count() < MIN_PASSWORD {
        return Err(ClientError::new("password", "Use a password of at least 8 characters."));
    }
    if password.len() > 1024 {
        return Err(ClientError::new("password", "That password is too long."));
    }
    if password.eq_ignore_ascii_case(username) {
        return Err(ClientError::new("password", "Your password can't be your username."));
    }
    Ok(())
}

/// What a password turns into, for one username.
pub struct Derived {
    username: String,
    unlock: Zeroizing<[u8; 32]>,
    pub check: String,
}

impl Derived {
    /// Slow on purpose. The username is the salt, so logging in needs no extra
    /// question to the server that would tell strangers who has an account.
    pub fn new(username: &str, password: &str) -> Result<Self, ClientError> {
        let username = validate::handle(username).map_err(|m| ClientError::new("invalid", m))?;
        let salt = signing::sha256_b64(format!("{FORMAT}\n{username}").as_bytes());
        let both = keyfile::derive::<64>(password, salt.as_bytes()).map_err(|_| failed())?;
        let mut unlock = Zeroizing::new([0u8; 32]);
        unlock.copy_from_slice(&both[..32]);
        Ok(Self { username, unlock, check: signing::encode(&both[32..]) })
    }

    fn cipher(&self) -> Result<XChaCha20Poly1305, ClientError> {
        XChaCha20Poly1305::new_from_slice(self.unlock.as_slice()).map_err(|_| failed())
    }

    fn context(&self) -> String {
        format!("{FORMAT}\n{}", self.username)
    }

    pub fn lock(&self, key: &Keypair) -> Result<PasswordLock, ClientError> {
        let mut nonce = [0u8; NONCE];
        getrandom::fill(&mut nonce).map_err(|_| failed())?;
        let locked = self
            .cipher()?
            .encrypt(&nonce.into(), Payload { msg: key.seed().as_slice(), aad: self.context().as_bytes() })
            .map_err(|_| failed())?;
        Ok(PasswordLock { check: self.check.clone(), vault: signing::encode(&[nonce.as_slice(), &locked].concat()) })
    }

    pub fn unlock(&self, vault: &str) -> Result<Keypair, ClientError> {
        let bad = || ClientError::new("password", "The server sent a damaged account key.");
        let vault = signing::decode::<{ PasswordLock::VAULT_BYTES }>(vault).ok_or_else(bad)?;
        let mut nonce = [0u8; NONCE];
        nonce.copy_from_slice(&vault[..NONCE]);
        let seed = self
            .cipher()?
            .decrypt(&nonce.into(), Payload { msg: &vault[NONCE..], aad: self.context().as_bytes() })
            .map(Zeroizing::new)
            .map_err(|_| bad())?;
        let seed: Zeroizing<[u8; 32]> = Zeroizing::new(seed.as_slice().try_into().map_err(|_| bad())?);
        Ok(Keypair::from_seed(&seed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_locks_and_unlocks_the_key() -> Result<(), ClientError> {
        let key = Keypair::from_seed(&[9; 32]);
        let ada = Derived::new("Ada", "correct horse")?;
        let lock = ada.lock(&key)?;
        assert_eq!(Derived::new("@ada ", "correct horse")?.unlock(&lock.vault)?.public_key(), key.public_key());
        for (name, password) in [("ada", "wrong horse"), ("eve", "correct horse")] {
            let other = Derived::new(name, password)?;
            assert_ne!(other.check, lock.check);
            assert!(other.unlock(&lock.vault).is_err());
        }
        assert_ne!(signing::encode(ada.unlock.as_slice()), lock.check, "the server must not learn the unlocking key");
        assert!(!lock.vault.contains(&signing::encode(&[9; 32])));
        Ok(())
    }

    #[test]
    fn weak_passwords_are_refused() {
        assert!(check_new("ada", "1234567").is_err());
        assert!(check_new("ada_lovelace", "Ada_Lovelace").is_err());
        assert!(check_new("ada", "żółwie12").is_ok());
    }
}
