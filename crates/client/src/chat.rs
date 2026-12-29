//! Chat messages are encrypted between the two people, so the server and
//! whoever runs it can't read them (X25519 + XChaCha20-Poly1305).
//!
//! The key follows from both accounts' keys and stays the same, which is what
//! lets every device of either person read the whole chat. The price: someone
//! who gets hold of an account's key can read its old messages too.
use crate::{ClientError, Keypair};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::Aead, aead::Payload};
use rivet_types::{signing, validate};

const FORMAT: &str = "rivet-chat-v1";
const NONCE: usize = 24;

fn cipher(me: &Keypair, other: &str) -> Option<XChaCha20Poly1305> {
    let shared = me.shared_with(other)?;
    let mut people = [me.public_key(), other.to_owned()];
    people.sort();
    let secret =
        zeroize::Zeroizing::new(format!("{FORMAT}\n{}\n{}", people.join("\n"), signing::encode(shared.as_slice())));
    let key = zeroize::Zeroizing::new(signing::sha256(secret.as_bytes()));
    XChaCha20Poly1305::new_from_slice(key.as_slice()).ok()
}

/// What a sealed text is for. It's part of what's checked, so one kind can
/// never be passed off as another.
#[derive(Clone, Copy)]
pub(crate) struct Purpose(&'static str);
const TEXT: Purpose = Purpose(FORMAT);
pub(crate) const STICKER: Purpose = Purpose("rivet-chat-sticker-v1");
pub(crate) const SAVED: Purpose = Purpose("rivet-saved-sticker-v1");

/// Who wrote it to whom is checked too, so a message can't be passed off as
/// the other person's.
fn context(Purpose(purpose): Purpose, from: &str, to: &str) -> String {
    format!("{purpose}\n{from}\n{to}")
}

pub(crate) fn lock(me: &Keypair, to: &str, purpose: Purpose, text: &str) -> Result<String, ClientError> {
    let failed = || ClientError::new("chat", "The message couldn't be encrypted.");
    let mut nonce = [0u8; NONCE];
    getrandom::fill(&mut nonce).map_err(|_| failed())?;
    let aad = context(purpose, &me.public_key(), to);
    let sealed = cipher(me, to)
        .ok_or_else(failed)?
        .encrypt(&nonce.into(), Payload { msg: text.as_bytes(), aad: aad.as_bytes() })
        .map_err(|_| failed())?;
    Ok(signing::encode(&[nonce.as_slice(), &sealed].concat()))
}

pub(crate) fn unlock(me: &Keypair, other: &str, mine: bool, purpose: Purpose, body: &str) -> Option<String> {
    let sealed = signing::decode_any(body)?;
    let (nonce, sealed) = sealed.split_at_checked(NONCE)?;
    let nonce: [u8; NONCE] = nonce.try_into().ok()?;
    let own = me.public_key();
    let aad = if mine { context(purpose, &own, other) } else { context(purpose, other, &own) };
    let text = cipher(me, other)?.decrypt(&nonce.into(), Payload { msg: sealed, aad: aad.as_bytes() }).ok()?;
    String::from_utf8(text).ok()
}

pub fn seal(me: &Keypair, to: &str, text: &str) -> Result<String, ClientError> {
    let text = validate::message(text).map_err(|m| ClientError::new("invalid", m))?;
    lock(me, to, TEXT, &text)
}

/// The text of a message, or nothing when it can't be read. `mine` says
/// whether this account sent it.
pub fn open(me: &Keypair, other: &str, mine: bool, body: &str) -> Option<String> {
    // Checked again here: the server can't, and the other app might not have.
    validate::message(&unlock(me, other, mine, TEXT, body)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_people_can_read_a_message() -> Result<(), ClientError> {
        let [ada, bob, eve] = [1, 2, 9].map(|n| Keypair::from_seed(&[n; 32]));
        let sealed = seal(&ada, &bob.public_key(), "zażółć 🙂")?;
        assert!(validate::sealed_message(&sealed));
        assert_eq!(open(&bob, &ada.public_key(), false, &sealed).as_deref(), Some("zażółć 🙂"));
        assert_eq!(open(&ada, &bob.public_key(), true, &sealed).as_deref(), Some("zażółć 🙂"));
        for stranger in [ada.public_key(), bob.public_key()] {
            assert_eq!(open(&eve, &stranger, false, &sealed), None);
        }
        // It can't be turned around and shown as if Bob had written it.
        assert_eq!(open(&ada, &bob.public_key(), false, &sealed), None);
        assert_ne!(sealed, seal(&ada, &bob.public_key(), "zażółć 🙂")?);
        Ok(())
    }

    #[test]
    fn bad_input_is_refused() {
        let ada = Keypair::from_seed(&[1; 32]);
        let bob = Keypair::from_seed(&[2; 32]).public_key();
        assert!(seal(&ada, &bob, "  \n ").is_err());
        assert!(seal(&ada, &bob, &"a".repeat(1001)).is_err());
        assert!(seal(&ada, &bob, &"🙂".repeat(1000)).is_ok_and(|s| validate::sealed_message(&s)));
        assert!(seal(&ada, &signing::encode(&[0; 32]), "hi").is_err(), "a weak key gives no secret");
        for body in ["", "!!", "AAAA"] {
            assert_eq!(open(&ada, &bob, false, body), None);
        }
    }
}
