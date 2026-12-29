use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use rivet_types::signing;
use zeroize::Zeroizing;

/// The account itself: whoever holds this key controls the account.
#[derive(Clone)]
pub struct Keypair(SigningKey);

impl Keypair {
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut seed = Zeroizing::new([0u8; 32]);
        getrandom::fill(seed.as_mut_slice())?;
        Ok(Self::from_seed(&seed))
    }

    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(seed))
    }

    /// The private half. Only for the system keychain and encrypted backups.
    pub fn seed(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0.to_bytes())
    }

    pub fn public_key(&self) -> String {
        signing::encode(self.0.verifying_key().as_bytes())
    }

    /// A secret that only this account and the other one can work out: each
    /// combines its own private key with the other's public key (X25519).
    pub(crate) fn shared_with(&self, public_key: &str) -> Option<Zeroizing<[u8; 32]>> {
        let other = VerifyingKey::from_bytes(&signing::decode::<32>(public_key)?).ok()?;
        if other.is_weak() {
            return None;
        }
        let own = Zeroizing::new(self.0.to_scalar_bytes());
        Some(Zeroizing::new(other.to_montgomery().mul_clamped(*own).to_bytes()))
    }

    pub fn sign(&self, message: &str) -> String {
        signing::encode(&self.0.sign(message.as_bytes()).to_bytes())
    }
}

impl std::fmt::Debug for Keypair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Keypair({})", self.public_key())
    }
}
