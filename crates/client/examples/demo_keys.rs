//! Prints the public keys of the local demo accounts used in `scripts/seed.sql`.
//! These keys are public on purpose and only exist in local databases.
fn main() {
    for (n, name) in ["ada", "bruno", "mod_demo"].iter().enumerate() {
        println!("{name} {}", rivet_client::Keypair::from_seed(&[n as u8 + 1; 32]).public_key());
    }
}
