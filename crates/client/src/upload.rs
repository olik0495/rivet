//! Sending photos and videos straight to the storage host.
use crate::{ApiClient, ClientError, Keypair};
use bytes::Bytes;
use futures_util::stream;
use reqwest::Url;
use rivet_types::{
    api::{NewUpload, NewUploads, UploadPermit, Uploads},
    signing,
    upload::{self, FileKind, Format},
};
use std::time::Duration;

const PIECE: usize = 64 * 1024;

/// A file that's ready to be sent.
#[derive(Clone)]
pub struct File {
    pub kind: FileKind,
    format: Format,
    data: Bytes,
}

impl File {
    /// Checks a file and takes out where it was recorded.
    pub fn new(kind: FileKind, mut data: Vec<u8>) -> Result<Self, ClientError> {
        let wrong = |m: &str| ClientError::new("invalid", m);
        let format = Format::of(&data)
            .ok_or_else(|| wrong("That file can't be used. Photos need to be JPEG files, and videos MP4 or WebM."))?;
        upload::check(kind, format, data.len() as i64).map_err(wrong)?;
        if format == Format::Mp4 {
            upload::remove_descriptions(&mut data).map_err(wrong)?;
        }
        Ok(Self { kind, format, data: data.into() })
    }

    pub fn size(&self) -> usize {
        self.data.len()
    }

    pub fn describe(&self) -> NewUpload {
        let sha256 = signing::sha256(&self.data).iter().map(|b| format!("{b:02x}")).collect();
        NewUpload { kind: self.kind, format: self.format, size: self.data.len() as i64, sha256 }
    }
}

impl ApiClient {
    /// Uploads files and returns their ids in the same order. `sent` hears how
    /// many bytes went out just now, and stops everything by returning false.
    pub async fn upload(
        &self,
        key: &Keypair,
        files: &[File],
        sent: impl Fn(usize) -> bool + Clone + Send + 'static,
    ) -> Result<Vec<String>, ClientError> {
        let new = NewUploads { files: files.iter().map(File::describe).collect() };
        let Uploads { files: permits } = self.call(key, "POST", "/v1/uploads", Some(&new)).await?;
        if permits.len() != files.len() {
            return Err(ClientError::new("bad_response", "The server sent something unexpected."));
        }
        for (file, permit) in files.iter().zip(&permits) {
            self.put(permit, file.data.clone(), sent.clone()).await?;
        }
        Ok(permits.into_iter().map(|p| p.id).collect())
    }

    pub async fn put(
        &self,
        permit: &UploadPermit,
        data: Bytes,
        sent: impl Fn(usize) -> bool + Send + 'static,
    ) -> Result<(), ClientError> {
        let url = Url::parse(&permit.url).map_err(|_| ClientError::new("config", "Invalid request."))?;
        // As strict as the server's own address: plain HTTP only in debug builds.
        if url.scheme() != "https" && self.origin.scheme() == "https" {
            return Err(ClientError::new("config", "The upload address must start with https://"));
        }
        let pieces = (0..data.len()).step_by(PIECE).map(move |at| {
            let piece = data.slice(at..data.len().min(at + PIECE));
            if sent(piece.len()) { Ok(piece) } else { Err(std::io::Error::other("cancelled")) }
        });
        // The permission is only checked at the start, so a slow connection has time.
        let mut request = self.http.put(url).timeout(Duration::from_secs(30 * 60));
        for (name, value) in &permit.headers {
            request = request.header(name, value);
        }
        let response = request.body(reqwest::Body::wrap_stream(stream::iter(pieces))).send().await;
        match response.map(|r| r.status().as_u16()) {
            Ok(200..300) => Ok(()),
            Ok(_) => Err(ClientError::new("storage", "The upload was refused. Please try again later.")),
            Err(_) => Err(ClientError::new("offline", "The upload stopped. Check your connection and try again.")),
        }
    }
}
