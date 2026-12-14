//! Fake one-hop transport and archive builders shared by the update tests.

#![allow(
    dead_code,
    unreachable_pub,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "each test binary uses a different subset of these helpers"
)]

use bytes::Bytes;
use flate2::Compression;
use flate2::write::GzEncoder;
use http::{HeaderMap, HeaderValue};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};
use timbre_edge_http::{HttpRequest, HttpResponse};
use timbre_edge_update::UpdateTransport;
use zip::write::SimpleFileOptions;

pub struct Sent {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

/// Answers by exact URL; anything unknown is a connect failure.
#[derive(Default)]
pub struct FakeTransport {
    routes: Mutex<Vec<(String, String, HttpResponse)>>,
    pub sent: Mutex<Vec<Sent>>,
}

impl FakeTransport {
    pub fn route(&self, method: &str, url: &str, response: HttpResponse) {
        self.routes
            .lock()
            .unwrap()
            .push((method.to_owned(), url.to_owned(), response));
    }

    pub fn urls(&self) -> Vec<String> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.url.clone())
            .collect()
    }
}

impl UpdateTransport for FakeTransport {
    fn send(&self, request: HttpRequest) -> Fallible<HttpResponse> {
        let method = request.method.as_str().to_owned();
        let url = request.url.as_str().to_owned();
        self.sent.lock().unwrap().push(Sent {
            method: method.clone(),
            url: url.clone(),
            headers: request.headers.clone(),
        });
        self.routes
            .lock()
            .unwrap()
            .iter()
            .find(|(m, u, _)| *m == method && *u == url)
            .map(|(_, _, r)| r.clone())
            .ok_or_else(|| {
                Box::new(ClientFailure::new(
                    timbre_edge_http::failures::CONNECT_FAILED,
                    RecoveryKind::ServerUnreachable,
                    "no route",
                ))
            })
    }
}

pub fn response(status: u16, headers: &[(&'static str, &str)], body: &[u8]) -> HttpResponse {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        map.insert(*name, HeaderValue::from_str(value).unwrap());
    }
    HttpResponse {
        status,
        headers: map,
        body: Bytes::copy_from_slice(body),
    }
}

pub fn redirect(to: &str) -> HttpResponse {
    response(302, &[("location", to)], b"")
}

#[derive(Clone, Copy)]
pub enum Entry<'a> {
    File(&'a str, &'a [u8]),
    Link(&'a str, &'a str),
}

pub fn zip_archive(entries: &[Entry<'_>]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for entry in entries {
        match entry {
            Entry::File(name, data) => {
                writer.start_file(*name, options).unwrap();
                writer.write_all(data).unwrap();
            }
            Entry::Link(name, target) => writer.add_symlink(*name, *target, options).unwrap(),
        }
    }
    writer.finish().unwrap().into_inner()
}

/// Raw names go straight into the header so traversal entries can be built.
pub fn tar_gz_archive(entries: &[Entry<'_>]) -> Vec<u8> {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for entry in entries {
        let mut header = tar::Header::new_old();
        let (name, data, kind, link): (&str, &[u8], tar::EntryType, Option<&str>) = match entry {
            Entry::File(name, data) => (name, data, tar::EntryType::Regular, None),
            Entry::Link(name, target) => (name, b"", tar::EntryType::Symlink, Some(target)),
        };
        let raw = &mut header.as_old_mut().name;
        raw[..name.len()].copy_from_slice(name.as_bytes());
        if let Some(target) = link {
            let raw = &mut header.as_old_mut().linkname;
            raw[..target.len()].copy_from_slice(target.as_bytes());
        }
        header.set_entry_type(kind);
        header.set_size(data.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append(&header, data).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

pub fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "timbre-update-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
