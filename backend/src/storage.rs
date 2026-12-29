//! The private bucket that holds uploaded photos and videos. It speaks the S3
//! protocol, so Backblaze B2 or any similar host works: see README.md.
//!
//! Files never pass through the Worker. An app gets permission to send exactly
//! one file, known by its hash, and links to look at files expire.
use crate::error::{ApiError, Res};
use hmac::{Hmac, KeyInit, Mac};
use rivet_types::{
    api::UploadPermit,
    upload::{Format, HEAD_BYTES},
};
use sha2::{Digest, Sha256};
use std::{
    cell::{Cell, RefCell},
    fmt::Write,
};
use worker::{CacheMode, Env, Fetch, Headers, Method, Request, RequestInit, RequestRedirect, Response};

/// Links stay the same for three days, so that apps can keep what they have
/// already downloaded, and then work for four more.
const LINK_ROUND: i64 = 3 * 86_400;
const LINK_SECONDS: i64 = 7 * 86_400;
const PREFIX: &str = "upload:";
const NO_BODY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// How an upload is written down in a post.
pub fn reference(id: &str) -> String {
    format!("{PREFIX}{id}")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

fn mac(key: &[u8], text: &str) -> [u8; 32] {
    // HMAC takes keys of any length, so this can't fail.
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(key) else { return [0; 32] };
    mac.update(text.as_bytes());
    mac.finalize().into_bytes().into()
}

/// The day (`20261231`) and the moment (`20261231T235959Z`) of a Unix time.
fn stamps(time: i64) -> (String, String) {
    let (days, second) = (time.div_euclid(86_400), time.rem_euclid(86_400));
    // Howard Hinnant's days-to-date algorithm, for years from 1970 on.
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    let date = format!("{year:04}{month:02}{day:02}");
    let moment = format!("{date}T{:02}{:02}{:02}Z", second / 3600, second / 60 % 60, second % 60);
    (date, moment)
}

struct Bucket {
    origin: String,
    host: String,
    /// `/` and the bucket's name, in front of every file.
    folder: String,
    region: String,
    key_id: String,
    secret: String,
    /// The signing key of the last day used: a page of posts needs many links.
    day_key: RefCell<(String, [u8; 32])>,
}

impl Bucket {
    fn sign(&self, date: &str, moment: &str, canonical: &str) -> String {
        if self.day_key.borrow().0 != date {
            let key = [self.region.as_str(), "s3", "aws4_request"]
                .iter()
                .fold(mac(format!("AWS4{}", self.secret).as_bytes(), date), |key, part| mac(&key, part));
            self.day_key.replace((date.to_owned(), key));
        }
        let text =
            format!("AWS4-HMAC-SHA256\n{moment}\n{}\n{}", self.scope(date), hex(&Sha256::digest(canonical.as_bytes())));
        hex(&mac(&self.day_key.borrow().1, &text))
    }

    fn scope(&self, date: &str) -> String {
        format!("{date}/{}/s3/aws4_request", self.region)
    }

    /// An address that lets anyone who has it see one file for a while.
    fn link(&self, file: &str, from: i64, seconds: i64) -> String {
        let (date, moment) = stamps(from);
        let path = format!("{}/{file}", self.folder);
        let query = format!(
            "X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential={}%2F{}&X-Amz-Date={moment}&X-Amz-Expires={seconds}\
             &X-Amz-SignedHeaders=host",
            self.key_id,
            self.scope(&date).replace('/', "%2F")
        );
        let canonical = format!("GET\n{path}\n{query}\nhost:{}\n\nhost\nUNSIGNED-PAYLOAD", self.host);
        format!("{}{path}?{query}&X-Amz-Signature={}", self.origin, self.sign(&date, &moment, &canonical))
    }

    /// The headers that make a request valid for about fifteen minutes.
    /// `headers` must be lowercase and in alphabetical order.
    fn headers(
        &self,
        method: &str,
        file: &str,
        query: &str,
        body_hash: &str,
        time: i64,
        headers: &[(&str, &str)],
    ) -> Vec<(String, String)> {
        let (date, moment) = stamps(time);
        let mut all: Vec<(&str, &str)> = headers.to_vec();
        all.extend([("host", self.host.as_str()), ("x-amz-content-sha256", body_hash), ("x-amz-date", &moment)]);
        all.sort_unstable();
        let names = all.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(";");
        let lines = all.iter().fold(String::new(), |out, (name, value)| out + name + ":" + value + "\n");
        let canonical = format!("{method}\n{}/{file}\n{query}\n{lines}\n{names}\n{body_hash}", self.folder);
        let signature = self.sign(&date, &moment, &canonical);
        let proof = format!(
            "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={names}, Signature={signature}",
            self.key_id,
            self.scope(&date)
        );
        all.iter()
            .filter(|(name, _)| *name != "host")
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .chain([("authorization".to_owned(), proof)])
            .collect()
    }
}

/// `None` inside when this server has no storage. Everything else still works.
pub struct Storage {
    bucket: Option<Bucket>,
    /// How many more requests this run may make. Cloudflare allows fifty.
    left: Cell<u32>,
}

fn failed(what: &str) -> ApiError {
    worker::console_error!("storage: {what}");
    ApiError::new(503, "storage", "Photos and videos can't be reached right now. Please try again later.")
}

impl Storage {
    pub fn new(env: &Env) -> Self {
        let read = |name: &str| {
            let value = env.var(name).ok()?.to_string();
            (!value.trim().is_empty()).then(|| value.trim().to_owned())
        };
        Self::with((|| {
            let origin = read("STORAGE_ENDPOINT")?.trim_end_matches('/').to_owned();
            let host = origin.split_once("://")?.1.to_owned();
            // s3.eu-central-003.backblazeb2.com
            let region = host.strip_prefix("s3.").and_then(|h| h.split('.').next()).unwrap_or("local").to_owned();
            Some(Bucket {
                folder: format!("/{}", read("STORAGE_BUCKET")?),
                key_id: read("STORAGE_KEY_ID")?,
                secret: read("STORAGE_KEY")?,
                origin,
                host,
                region,
                day_key: RefCell::default(),
            })
        })())
    }

    fn with(bucket: Option<Bucket>) -> Self {
        Self { bucket, left: Cell::new(40) }
    }

    pub fn is_on(&self) -> bool {
        self.bucket.is_some()
    }

    fn bucket(&self) -> Res<&Bucket> {
        self.bucket.as_ref().ok_or_else(|| {
            ApiError::new(
                501,
                "no_storage",
                "This server doesn't take photos and videos yet. You can still use a link.",
            )
        })
    }

    /// The address to show for something stored with a post or profile: a
    /// fresh link for uploads, and links to other sites as they are.
    pub fn link(&self, stored: &str) -> Option<String> {
        let Some(id) = stored.strip_prefix(PREFIX) else { return Some(stored.to_owned()) };
        let bucket = self.bucket.as_ref()?;
        let now = crate::auth::now();
        Some(bucket.link(id, now - now % LINK_ROUND, LINK_SECONDS))
    }

    /// Lets an app send one file. The storage host refuses anything with
    /// another hash, size or type.
    pub fn permit(&self, id: &str, format: Format, size: i64, sha256: &str) -> Res<UploadPermit> {
        let bucket = self.bucket()?;
        let size = size.to_string();
        let headers = [
            // Nothing ever changes under the same name.
            ("cache-control", "private, max-age=31536000, immutable"),
            ("content-length", size.as_str()),
            ("content-type", format.content_type()),
        ];
        Ok(UploadPermit {
            id: id.to_owned(),
            url: format!("{}{}/{id}", bucket.origin, bucket.folder),
            headers: bucket.headers("PUT", id, "", sha256, crate::auth::now(), &headers),
        })
    }

    async fn ask(&self, method: Method, id: &str, query: &str, extra: &[(&str, &str)]) -> Res<Response> {
        let bucket = self.bucket()?;
        let left = self.left.get().checked_sub(1).ok_or_else(|| failed("the rest has to wait"))?;
        self.left.set(left);
        let headers = Headers::new();
        for (name, value) in bucket.headers(method.as_ref(), id, query, NO_BODY, crate::auth::now(), extra) {
            headers.set(&name, &value)?;
        }
        let mut init = RequestInit::new();
        init.with_method(method)
            .with_headers(headers)
            .with_cache(CacheMode::NoStore)
            .with_redirect(RequestRedirect::Manual);
        let question = if query.is_empty() { String::new() } else { format!("?{query}") };
        let url = format!("{}{}/{id}{question}", bucket.origin, bucket.folder);
        Fetch::Request(Request::new_with_init(&url, &init)?).send().await.map_err(|e| failed(&e.to_string()))
    }

    /// What a file really is and how large, or nothing when it isn't there.
    pub async fn look(&self, id: &str) -> Res<Option<(Option<Format>, i64)>> {
        let range = format!("bytes=0-{}", HEAD_BYTES - 1);
        let mut answer = self.ask(Method::Get, id, "", &[("range", &range)]).await?;
        match answer.status_code() {
            206 => {
                let range = answer.headers().get("content-range")?.unwrap_or_default();
                let size = range.rsplit('/').next().and_then(|n| n.parse().ok()).ok_or_else(|| failed("no size"))?;
                Ok(Some((Format::of(&answer.bytes().await?), size)))
            }
            // A file shorter than what was asked for is no photo or video.
            200 | 416 => Ok(Some((None, 0))),
            404 => Ok(None),
            code => Err(failed(&format!("looking gave {code}"))),
        }
    }

    /// Deletes a file for good. The host keeps every version that was sent,
    /// and once the newest is gone, the one before it is back. So this goes on
    /// until nothing is left.
    pub async fn delete(&self, id: &str) -> Res<()> {
        loop {
            let found = self.ask(Method::Head, id, "", &[]).await?;
            let version = match found.status_code() {
                200 => found.headers().get("x-amz-version-id")?,
                404 => return Ok(()),
                code => return Err(failed(&format!("finding a version gave {code}"))),
            };
            // Without naming a version, the file would only be hidden. These
            // are unreserved characters; others would need another encoding.
            let version = version
                .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b)))
                .ok_or_else(|| failed("no version to delete"))?;
            match self.ask(Method::Delete, id, &format!("versionId={version}"), &[]).await?.status_code() {
                200 | 204 | 404 => {}
                code => return Err(failed(&format!("deleting gave {code}"))),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keys and results from Amazon's own description of the protocol.
    fn example() -> Bucket {
        Bucket {
            origin: "https://examplebucket.s3.amazonaws.com".into(),
            host: "examplebucket.s3.amazonaws.com".into(),
            folder: String::new(),
            region: "us-east-1".into(),
            key_id: "AKIAIOSFODNN7EXAMPLE".into(),
            secret: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
            day_key: RefCell::default(),
        }
    }
    const TIME: i64 = 1_369_353_600; // 24 May 2013

    #[test]
    fn links_are_signed_as_amazon_describes() {
        let link = example().link("test.txt", TIME, 86_400);
        let signature = "aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404";
        assert!(link.ends_with(&format!("&X-Amz-Signature={signature}")), "{link}");
    }

    #[test]
    fn requests_are_signed_as_amazon_describes() {
        let headers = example().headers("GET", "test.txt", "", NO_BODY, TIME, &[("range", "bytes=0-9")]);
        let proof = headers.iter().find(|(name, _)| name == "authorization").map(|(_, value)| value.as_str());
        let signature = "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41";
        assert!(proof.is_some_and(|p| p.ends_with(signature)), "{proof:?}");
    }

    #[test]
    fn dates_are_right() {
        for (time, moment) in [
            (0, "19700101T000000Z"),
            (TIME, "20130524T000000Z"),
            (951_782_399, "20000228T235959Z"),
            (951_782_400, "20000229T000000Z"),
            (1_798_761_599, "20261231T235959Z"),
            (4_107_542_400, "21000301T000000Z"),
        ] {
            assert_eq!(stamps(time).1, moment);
        }
    }

    #[test]
    fn links_to_other_sites_stay_as_they_are() {
        let off = Storage::with(None);
        assert_eq!(off.link("https://example.org/a.mp4").as_deref(), Some("https://example.org/a.mp4"));
        assert_eq!(off.link("upload:abc.mp4"), None);
        assert!(off.permit("a.jpg", Format::Jpeg, 1, NO_BODY).is_err_and(|e| e.code == "no_storage"));
    }
}
