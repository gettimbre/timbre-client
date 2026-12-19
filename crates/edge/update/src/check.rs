//! Latest-release lookup: the API with `If-None-Match` first (a `304` does
//! not count against the anonymous limit), then the `releases/latest`
//! redirect when the API refuses.

use crate::cache::UpdateCache;
use crate::events::failures;
use crate::policy;
use crate::transport::{self, Limits, UpdateTransport, bad_response};
use crate::version::Version;
use http::Method;
use serde::Deserialize;
use std::time::Duration;
use timbre_client_kernel::Fallible;

const API_LIMITS: Limits = Limits {
    max_bytes: 1024 * 1024,
    timeout: Duration::from_secs(20),
};
const MAX_ETAG: usize = 128;

/// Where the answer came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckSource {
    /// Fresh `200` from the releases API.
    Api,
    /// `304 Not Modified`; the cached version stands.
    NotModified,
    /// The `releases/latest` web redirect.
    Redirect,
}

/// Newest published release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LatestRelease {
    /// Its version.
    pub version: Version,
    /// Its release page, built locally from the version.
    pub release_url: String,
    /// Which path answered.
    pub source: CheckSource,
}

const MAX_NOTES_BYTES: usize = 8 * 1024;

#[derive(Deserialize)]
struct ReleaseWire {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
}

fn clip_notes(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() <= MAX_NOTES_BYTES {
        return Some(trimmed.to_owned());
    }
    let mut end = MAX_NOTES_BYTES;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    Some(trimmed.get(..end).unwrap_or("").to_owned())
}

fn usable_etag(raw: Option<&str>) -> Option<String> {
    raw.filter(|tag| {
        !tag.is_empty() && tag.len() <= MAX_ETAG && tag.bytes().all(|b| (0x21..0x7f).contains(&b))
    })
    .map(str::to_owned)
}

fn remember(
    cache: &mut UpdateCache,
    version: &Version,
    etag: Option<String>,
    notes: Option<String>,
    published_at: Option<String>,
    now: u64,
) {
    let changed = cache.latest_version.as_deref() != Some(version.to_string().as_str());
    cache.checked_at = now;
    cache.etag = etag;
    cache.latest_version = Some(version.to_string());
    cache.release_url = Some(policy::release_page(version));
    if notes.is_some() || changed {
        cache.release_notes = notes;
    }
    if published_at.is_some() || changed {
        cache.published_at = published_at;
    }
}

fn via_api(
    transport: &dyn UpdateTransport,
    cache: &mut UpdateCache,
    now: u64,
) -> Fallible<LatestRelease> {
    let cached = cache
        .latest_version
        .as_deref()
        .and_then(|v| Version::parse(v).ok());
    let mut headers = vec![(
        "Accept".to_owned(),
        "application/vnd.github+json".to_owned(),
    )];
    if let (Some(etag), Some(_)) = (cache.etag.as_deref(), cached.as_ref()) {
        headers.push(("If-None-Match".to_owned(), etag.to_owned()));
    }
    let response = transport::fetch(
        transport,
        &Method::GET,
        policy::latest_api_url()?,
        &headers,
        API_LIMITS,
    )?;
    match (response.status, cached) {
        (304, Some(version)) => {
            cache.checked_at = now;
            Ok(LatestRelease {
                release_url: policy::release_page(&version),
                version,
                source: CheckSource::NotModified,
            })
        }
        (200, _) => {
            let wire: ReleaseWire = serde_json::from_slice(&response.body)
                .map_err(|err| bad_response(err.to_string()))?;
            let version = Version::parse(&wire.tag_name)?;
            remember(
                cache,
                &version,
                usable_etag(response.header("etag")),
                clip_notes(wire.body.as_deref()),
                wire.published_at.filter(|s| s.len() <= 64),
                now,
            );
            Ok(LatestRelease {
                release_url: policy::release_page(&version),
                version,
                source: CheckSource::Api,
            })
        }
        (status, _) => Err(bad_response(format!("releases API status {status}"))),
    }
}

fn via_redirect(
    transport: &dyn UpdateTransport,
    cache: &mut UpdateCache,
    now: u64,
) -> Fallible<LatestRelease> {
    let target = transport::head_redirect(transport, &policy::latest_page_url()?, API_LIMITS)?;
    let version = policy::tag_from_latest_redirect(&target)?;
    // The API ETag described another answer; keeping it could later turn a
    // 304 into this stale version.
    remember(cache, &version, None, None, None, now);
    Ok(LatestRelease {
        release_url: policy::release_page(&version),
        version,
        source: CheckSource::Redirect,
    })
}

/// Look up the latest release version of an allowed Timbre `repo` via the
/// `releases/latest` redirect first (avoiding anonymous API rate limits),
/// falling back to the releases API.
///
/// # Errors
/// Returns `update.url_refused` if any hop leaves the allowlist, or the lookup
/// failure if both redirect and API fail.
pub fn latest_version_for_repo(
    transport: &dyn UpdateTransport,
    repo: policy::ReleaseRepo,
) -> Fallible<Version> {
    let redirect =
        transport::head_redirect(transport, &policy::latest_page_url_for(repo)?, API_LIMITS)
            .and_then(|target| policy::tag_from_latest_redirect_for(repo, &target));
    match redirect {
        Ok(version) => Ok(version),
        Err(err) if err.code == failures::URL_REFUSED => Err(err),
        Err(_) => {
            let headers = vec![(
                "Accept".to_owned(),
                "application/vnd.github+json".to_owned(),
            )];
            let response = transport::fetch(
                transport,
                &Method::GET,
                policy::latest_api_url_for(repo)?,
                &headers,
                API_LIMITS,
            )?;
            if response.status != 200 {
                return Err(bad_response(format!(
                    "releases API status {}",
                    response.status
                )));
            }
            let wire: ReleaseWire = serde_json::from_slice(&response.body)
                .map_err(|err| bad_response(err.to_string()))?;
            Version::parse(&wire.tag_name)
        }
    }
}

/// Look up the latest release and record the answer in `cache`.
///
/// # Errors
/// Returns `update.url_refused` as soon as the API path leaves the
/// allowlist, otherwise the redirect fallback's failure when both paths fail.
pub fn check_latest(
    transport: &dyn UpdateTransport,
    cache: &mut UpdateCache,
    now: u64,
) -> Fallible<LatestRelease> {
    match via_api(transport, cache, now) {
        Ok(latest) => Ok(latest),
        // A refused hop is an attack signal, not an outage; no fallback.
        Err(api_err) if api_err.code == failures::URL_REFUSED => Err(api_err),
        Err(api_err) => via_redirect(transport, cache, now).map_err(|mut err| {
            let detail = format!(
                "api: {}; redirect: {}",
                api_err.detail.as_deref().unwrap_or(api_err.code.as_str()),
                err.detail.as_deref().unwrap_or(err.code.as_str())
            );
            err.detail = Some(detail);
            err
        }),
    }
}
