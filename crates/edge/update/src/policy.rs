//! Where update traffic may go. The repository slug and every URL are built
//! here from constants, so neither config nor an API answer can point the
//! updater anywhere else.

use crate::events::failures;
use crate::version::Version;
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};
use url::Url;

/// Release repository of the desktop client.
pub const REPO: &str = "gettimbre/timbre-client";

/// Official GitHub repositories allowed for verified release fetches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseRepo {
    /// Desktop client (`gettimbre/timbre-client`).
    Client,
    /// Timbre server (`gettimbre/timbre`).
    Server,
    /// Provider plugins (`gettimbre/timbre-providers`).
    Providers,
}

impl ReleaseRepo {
    /// GitHub `owner/name` slug for this repository.
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Client => REPO,
            Self::Server => "gettimbre/timbre",
            Self::Providers => "gettimbre/timbre-providers",
        }
    }
}

/// Hosts a release lookup or download may touch, including redirect targets.
pub const ALLOWED_HOSTS: &[&str] = &[
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

/// Redirect hops followed before giving up.
pub const MAX_REDIRECTS: usize = 5;

/// `User-Agent` sent with every update request; nothing else identifies the client.
pub fn user_agent() -> String {
    format!("timbre-desktop/{}", env!("CARGO_PKG_VERSION"))
}

fn refused(detail: String) -> Box<ClientFailure> {
    Box::new(
        ClientFailure::new(
            failures::URL_REFUSED,
            RecoveryKind::Internal,
            "The update source is not an allowed GitHub address.",
        )
        .with_detail(detail),
    )
}

/// Accept only `https` on the default port to an allowlisted host, without
/// credentials.
///
/// # Errors
/// Returns `update.url_refused` naming the scheme or host that failed.
pub fn check_url(url: &Url) -> Fallible {
    if url.scheme() != "https" {
        return Err(refused(format!("scheme {}", url.scheme())));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(refused("credentials in URL".to_owned()));
    }
    if url.port().is_some_and(|port| port != 443) {
        return Err(refused("non-default port".to_owned()));
    }
    let host = url.host_str().unwrap_or_default();
    if !ALLOWED_HOSTS.contains(&host) {
        return Err(refused(format!("host {host}")));
    }
    Ok(())
}

fn fixed(text: &str) -> Fallible<Url> {
    Url::parse(text).map_err(|err| refused(err.to_string()))
}

/// `GET` target for the latest published release of `repo`.
///
/// # Errors
/// Never in practice; the text is a constant.
pub fn latest_api_url_for(repo: ReleaseRepo) -> Fallible<Url> {
    fixed(&format!(
        "https://api.github.com/repos/{}/releases/latest",
        repo.slug()
    ))
}

/// `GET` target for the latest published release.
///
/// # Errors
/// Never in practice; the text is a constant.
pub fn latest_api_url() -> Fallible<Url> {
    latest_api_url_for(ReleaseRepo::Client)
}

/// Web page whose redirect names the latest tag of `repo`.
///
/// # Errors
/// Never in practice; the text is a constant.
pub fn latest_page_url_for(repo: ReleaseRepo) -> Fallible<Url> {
    fixed(&format!(
        "https://github.com/{}/releases/latest",
        repo.slug()
    ))
}

/// Web page whose redirect names the latest tag; used when the API is rate limited.
///
/// # Errors
/// Never in practice; the text is a constant.
pub fn latest_page_url() -> Fallible<Url> {
    latest_page_url_for(ReleaseRepo::Client)
}

/// Release list, offered when no package command applies.
pub fn releases_page() -> String {
    format!("https://github.com/{REPO}/releases")
}

/// Human release page for `version`.
pub fn release_page(version: &Version) -> String {
    format!("https://github.com/{REPO}/releases/tag/{}", version.tag())
}

/// Download URL of one asset of the `version` release in `repo`.
///
/// # Errors
/// Returns `update.url_refused` if `asset` is not a plain file name.
pub fn asset_url_for(repo: ReleaseRepo, version: &Version, asset: &str) -> Fallible<Url> {
    if asset.is_empty()
        || !asset
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        || asset.starts_with('.')
    {
        return Err(refused(format!("asset name {asset}")));
    }
    fixed(&format!(
        "https://github.com/{}/releases/download/{}/{asset}",
        repo.slug(),
        version.tag()
    ))
}

/// Download URL of one asset of the `version` release.
///
/// # Errors
/// Returns `update.url_refused` if `asset` is not a plain file name.
pub fn asset_url(version: &Version, asset: &str) -> Fallible<Url> {
    asset_url_for(ReleaseRepo::Client, version, asset)
}

/// Read the tag out of a `releases/latest` redirect target for `repo`.
///
/// # Errors
/// Returns `update.url_refused` when the target leaves the allowlist or `repo`,
/// or `update.bad_version` when the tag is not a version.
pub fn tag_from_latest_redirect_for(repo: ReleaseRepo, target: &Url) -> Fallible<Version> {
    check_url(target)?;
    let prefix = format!("/{}/releases/tag/", repo.slug());
    let tag = (target.host_str() == Some("github.com"))
        .then(|| target.path().strip_prefix(prefix.as_str()))
        .flatten()
        .ok_or_else(|| refused(format!("redirect path {}", target.path())))?;
    Version::parse(tag)
}

/// Read the tag out of a `releases/latest` redirect target such as
/// `https://github.com/gettimbre/timbre-client/releases/tag/v0.1.4`.
///
/// # Errors
/// Returns `update.url_refused` when the target leaves the allowlist or the
/// repository, or `update.bad_version` when the tag is not a version.
pub fn tag_from_latest_redirect(target: &Url) -> Fallible<Version> {
    tag_from_latest_redirect_for(ReleaseRepo::Client, target)
}

#[cfg(test)]
mod tests {
    use super::{asset_url, check_url, tag_from_latest_redirect};
    use url::Url;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn only_https_github_hosts_pass() {
        assert!(check_url(&url("https://api.github.com/repos/x")).is_ok());
        assert!(check_url(&url("https://release-assets.githubusercontent.com/a?b=c")).is_ok());
        for bad in [
            "http://github.com/gettimbre/timbre-client",
            "https://github.com.evil.test/x",
            "https://evil.test/github.com",
            "https://user:pw@github.com/x",
            "https://github.com:8443/x",
            "file:///C:/Windows/System32/cmd.exe",
            "https://raw.githubusercontent.com/x",
        ] {
            assert!(check_url(&url(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn redirect_tag_must_stay_in_the_repository() {
        let ok = tag_from_latest_redirect(&url(
            "https://github.com/gettimbre/timbre-client/releases/tag/v0.1.4",
        ));
        assert_eq!(ok.map(|v| v.to_string()).ok(), Some("0.1.4".to_owned()));
        for bad in [
            "https://github.com/other/timbre-client/releases/tag/v9.9.9",
            "https://api.github.com/gettimbre/timbre-client/releases/tag/v9.9.9",
            "http://github.com/gettimbre/timbre-client/releases/tag/v9.9.9",
            "https://github.com/gettimbre/timbre-client/releases/tag/v9.9.9/../../x",
        ] {
            assert!(tag_from_latest_redirect(&url(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn asset_names_cannot_climb_out_of_the_release() {
        let v = crate::Version::parse("0.1.4").unwrap();
        assert!(asset_url(&v, "SHA256SUMS.txt").is_ok());
        for bad in ["../x", "a/b", "", ".hidden", "a%2fb", "a b"] {
            assert!(asset_url(&v, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn server_and_provider_repos_stay_scoped_to_official_slugs() {
        use super::{ReleaseRepo, asset_url_for, tag_from_latest_redirect_for};
        let v = crate::Version::parse("0.1.4").unwrap();
        assert_eq!(
            asset_url_for(ReleaseRepo::Server, &v, "SHA256SUMS.txt")
                .unwrap()
                .as_str(),
            "https://github.com/gettimbre/timbre/releases/download/v0.1.4/SHA256SUMS.txt"
        );
        assert_eq!(
            asset_url_for(ReleaseRepo::Providers, &v, "SHA256SUMS.txt")
                .unwrap()
                .as_str(),
            "https://github.com/gettimbre/timbre-providers/releases/download/v0.1.4/SHA256SUMS.txt"
        );
        let ok = tag_from_latest_redirect_for(
            ReleaseRepo::Providers,
            &url("https://github.com/gettimbre/timbre-providers/releases/tag/v0.1.3"),
        );
        assert_eq!(ok.map(|ver| ver.to_string()).ok(), Some("0.1.3".to_owned()));
        // A redirect pointing at a different official repo is rejected for Providers.
        assert!(
            tag_from_latest_redirect_for(
                ReleaseRepo::Providers,
                &url("https://github.com/gettimbre/timbre/releases/tag/v0.1.4"),
            )
            .is_err()
        );
    }
}
