//! A sticker is encrypted once, with a key of its own, so the same one can go
//! into many chats. Whoever has its reference can open it. References only
//! travel encrypted: inside messages, or locked for the account itself.
use crate::{ClientError, Keypair, chat};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::Aead, aead::Payload};
use rivet_types::{signing, sticker};

const FORMAT: &[u8] = b"rivet-sticker-v1";
const NONCE: usize = 24;

/// Written as `id.key`.
#[derive(Clone, PartialEq, Debug)]
pub struct Sticker {
    pub id: String,
    key: [u8; 32],
}

impl std::fmt::Display for Sticker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.id, signing::encode(&self.key))
    }
}

impl Sticker {
    pub fn parse(text: &str) -> Option<Self> {
        let (id, key) = text.split_once('.')?;
        Some(Self { id: sticker::is_id(id).then(|| id.to_owned())?, key: signing::decode(key)? })
    }

    /// Encrypts a clean picture. Returns the sticker and what the server gets.
    pub fn make(picture: &[u8]) -> Result<(Self, String), ClientError> {
        let failed = || ClientError::new("sticker", "The sticker couldn't be encrypted.");
        let (mut key, mut nonce) = ([0; 32], [0; NONCE]);
        getrandom::fill(&mut key).map_err(|_| failed())?;
        getrandom::fill(&mut nonce).map_err(|_| failed())?;
        let sealed = XChaCha20Poly1305::new_from_slice(&key)
            .map_err(|_| failed())?
            .encrypt(&nonce.into(), Payload { msg: picture, aad: FORMAT })
            .map_err(|_| failed())?;
        let data = signing::encode(&[nonce.as_slice(), &sealed].concat());
        Ok((Self { id: sticker::id_of(&data), key }, data))
    }

    /// The picture, or nothing when this isn't the sticker that was meant.
    pub fn open(&self, data: &str) -> Option<Vec<u8>> {
        if data.len() > sticker::MAX_TEXT || sticker::id_of(data) != self.id {
            return None;
        }
        let bytes = signing::decode_any(data)?;
        let (nonce, sealed) = bytes.split_at_checked(NONCE)?;
        let nonce: [u8; NONCE] = nonce.try_into().ok()?;
        let cipher = XChaCha20Poly1305::new_from_slice(&self.key).ok()?;
        cipher.decrypt(&nonce.into(), Payload { msg: sealed, aad: FORMAT }).ok()
    }

    /// For a chat message.
    pub fn seal(&self, me: &Keypair, to: &str) -> Result<String, ClientError> {
        chat::lock(me, to, chat::STICKER, &self.to_string())
    }

    pub fn from_message(me: &Keypair, other: &str, mine: bool, body: &str) -> Option<Self> {
        Self::parse(&chat::unlock(me, other, mine, chat::STICKER, body)?)
    }

    /// For this account's own collection.
    pub fn seal_for_me(&self, me: &Keypair) -> Result<String, ClientError> {
        chat::lock(me, &me.public_key(), chat::SAVED, &self.to_string())
    }

    pub fn from_collection(me: &Keypair, body: &str) -> Option<Self> {
        Self::parse(&chat::unlock(me, &me.public_key(), true, chat::SAVED, body)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rivet_types::validate::sealed_message;

    #[test]
    fn only_the_reference_opens_a_sticker() -> Result<(), ClientError> {
        let picture = sticker::sample(7);
        let (made, data) = Sticker::make(&picture)?;
        assert!(sticker::check_sealed(&data).is_ok());
        assert_eq!(made.open(&data).as_deref(), Some(picture.as_slice()));
        assert_eq!(Sticker::parse(&made.to_string()), Some(made.clone()));

        let (other, other_data) = Sticker::make(&picture)?;
        assert_ne!(data, other_data);
        assert_eq!(made.open(&other_data), None, "the server can't swap stickers");
        assert_eq!(Sticker { id: made.id.clone(), key: other.key }.open(&data), None);

        let full = sticker::MAX_BYTES;
        assert!(sticker::check_sealed(&Sticker::make(&vec![1; full])?.1).is_ok(), "the largest one fits");
        for bad in ["", ".", "a.b", &made.id, &format!("../x.{}", signing::encode(&made.key))] {
            assert_eq!(Sticker::parse(bad), None);
        }
        Ok(())
    }

    #[test]
    fn references_stay_between_the_right_people() -> Result<(), ClientError> {
        let [ada, bob, eve] = [1, 2, 9].map(|n| Keypair::from_seed(&[n; 32]));
        let (made, _) = Sticker::make(&sticker::sample(7))?;
        let sent = made.seal(&ada, &bob.public_key())?;
        let saved = made.seal_for_me(&ada)?;
        assert!(sealed_message(&sent) && sealed_message(&saved));
        assert_eq!(Sticker::from_message(&bob, &ada.public_key(), false, &sent), Some(made.clone()));
        assert_eq!(Sticker::from_message(&eve, &ada.public_key(), false, &sent), None);
        assert_eq!(Sticker::from_collection(&ada, &saved), Some(made.clone()));
        assert_eq!(Sticker::from_collection(&bob, &saved), None);

        // Text never turns into a sticker, or the other way round.
        assert_eq!(chat::open(&bob, &ada.public_key(), false, &sent), None);
        let text = chat::seal(&ada, &bob.public_key(), &made.to_string())?;
        assert_eq!(Sticker::from_message(&bob, &ada.public_key(), false, &text), None);
        Ok(())
    }
}
