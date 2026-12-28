//! Keeps the private key in the system's own protected storage: Credential
//! Manager on Windows, Secret Service on Linux, Keystore on Android. There is
//! deliberately no plain-file fallback.
use keyring_core::{Entry, Error};
use rivet_client::{ClientError, Keypair};
use zeroize_seed::to_seed;

pub struct Vault {
    user: String,
}

fn failed(error: Error) -> ClientError {
    let hint = if cfg!(target_os = "linux") {
        "Rivet couldn't reach your system keychain. Install and unlock GNOME Keyring or KWallet, then try again."
    } else {
        "Rivet couldn't use this device's protected key storage."
    };
    eprintln!("key storage: {error}");
    ClientError::new("keychain", hint)
}

impl Vault {
    /// `profile` keeps several local test accounts apart in debug builds.
    pub fn new(profile: &str) -> Self {
        Self { user: format!("account{profile}") }
    }

    fn entry(&self) -> Result<Entry, ClientError> {
        if keyring_core::get_default_store().is_none() {
            #[cfg(windows)]
            let store = windows_native_keyring_store::Store::new();
            #[cfg(target_os = "linux")]
            let store = zbus_secret_service_keyring_store::Store::new();
            #[cfg(target_os = "android")]
            let store = android_native_keyring_store::Store::new();
            keyring_core::set_default_store(store.map_err(failed)?);
        }
        Entry::new("Rivet account key", &self.user).map_err(failed)
    }

    pub fn load(&self) -> Result<Option<Keypair>, ClientError> {
        match self.entry()?.get_secret() {
            Ok(secret) => Ok(to_seed(secret).map(|seed| Keypair::from_seed(&seed))),
            Err(Error::NoEntry) => Ok(None),
            Err(e) => Err(failed(e)),
        }
    }

    pub fn save(&self, key: &Keypair) -> Result<(), ClientError> {
        self.entry()?.set_secret(key.seed().as_slice()).map_err(failed)
    }

    pub fn delete(&self) -> Result<(), ClientError> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(e) => Err(failed(e)),
        }
    }
}

mod zeroize_seed {
    /// Moves the key into a fixed buffer and wipes the original copy.
    pub fn to_seed(mut secret: Vec<u8>) -> Option<[u8; 32]> {
        let seed = secret.as_slice().try_into().ok();
        secret.fill(0);
        std::hint::black_box(&secret);
        seed
    }
}
