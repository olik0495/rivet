//! Reads the repo and API address from `rivet.config.json`, and refuses to
//! make a release build that would talk to nothing or to localhost.
use std::{env, fs};

fn main() {
    let path = "../../rivet.config.json";
    println!("cargo:rerun-if-changed={path}");
    println!("cargo:rerun-if-env-changed=RIVET_API_URL");
    let text = fs::read_to_string(path).expect("rivet.config.json is missing");
    let config: serde_json::Value = serde_json::from_str(&text).expect("rivet.config.json isn't valid JSON");
    let value = |key: &str| config[key].as_str().unwrap_or_default().trim().to_owned();

    let api = env::var("RIVET_API_URL").ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| value("api_url"));
    if env::var("PROFILE").as_deref() == Ok("release") {
        let public = url::Url::parse(&api).ok().filter(|u| u.scheme() == "https").and_then(|u| match u.host() {
            Some(url::Host::Domain(d)) if d.contains('.') && !d.ends_with(".localhost") => Some(()),
            _ => None,
        });
        assert!(
            public.is_some(),
            "Release builds need the public API address. Set \"api_url\" in rivet.config.json (now {api:?})."
        );
    }
    println!("cargo:rustc-env=RIVET_BUILD_API={api}");
    println!("cargo:rustc-env=RIVET_BUILD_REPO={}", value("repo"));
    tauri_build::build();
}
