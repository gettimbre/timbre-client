#!/bin/sh
# Install a prebuilt Timbre desktop client on Linux x86_64 or macOS arm64.
# The repository is private, so the script itself needs a token too:
#
#   curl -fsSL -H "Authorization: Bearer $GH_TOKEN" \
#     https://raw.githubusercontent.com/gettimbre/timbre-client/main/install.sh | sh
#
# GITHUB_TOKEN, GH_TOKEN
#                    a token with read access to gettimbre/timbre-client; without
#                    one an authenticated `gh` CLI is used when present
# TIMBRE_VERSION     release tag to install (default: the latest release)
# TIMBRE_INSTALL_DIR where the binary goes (default: $HOME/.local/bin)
# TIMBRE_BASE_URL    a directory holding the archives and SHA256SUMS.txt, used
#                    instead of the release downloads; for testing this script
#                    against a local copy
# TIMBRE_NO_SHORTCUT set to 1 to skip the Linux launcher entry
#
# On Linux the launcher entry goes to $XDG_DATA_HOME/applications/timbre.desktop
# and its icon to $XDG_DATA_HOME/icons/hicolor/256x256/apps/timbre.png
# (XDG_DATA_HOME defaults to $HOME/.local/share).

set -eu

repo=gettimbre/timbre-client
api=https://api.github.com/repos/$repo

fail() {
    printf 'timbre install: %s\n' "$*" >&2
    exit 1
}

unauthorized() {
    fail "GitHub answered $1 for $2: the release does not exist or the request is not authorized. $repo is private: set GITHUB_TOKEN or GH_TOKEN to a token with read access to it, or sign in with \`gh auth login\`"
}

os=$(uname -s)
arch=$(uname -m)
# A shell under Rosetta reports x86_64 on an arm64 Mac.
if [ "$os" = Darwin ] && [ "$arch" = x86_64 ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then
    arch=arm64
fi
case "$os/$arch" in
    Linux/x86_64 | Linux/amd64) target=x86_64-unknown-linux-gnu ;;
    Darwin/arm64 | Darwin/aarch64) target=aarch64-apple-darwin ;;
    *) fail "no prebuilt binary for $os $arch; build from source: https://github.com/$repo#build-from-source" ;;
esac

command -v curl >/dev/null 2>&1 || fail "curl is required"

if command -v sha256sum >/dev/null 2>&1; then
    sha256() { sha256sum "$1" | cut -d ' ' -f 1; }
elif command -v shasum >/dev/null 2>&1; then
    sha256() { shasum -a 256 "$1" | cut -d ' ' -f 1; }
else
    fail "sha256sum or shasum is required to verify the download"
fi

token=${GITHUB_TOKEN:-${GH_TOKEN:-}}
use_gh=0
if [ -z "$token" ] && command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
    use_gh=1
fi

tmp=$(mktemp -d 2>/dev/null || mktemp -d -t timbre)
trap 'rm -rf "$tmp"' EXIT INT TERM

# get URL OUT [ACCEPT]: download with the token when there is one; 401, 403 and
# 404 get the token hint, since GitHub answers 404 for a private repository.
get() {
    if [ -n "$token" ]; then
        code=$(curl -sSL -o "$2" -w '%{http_code}' -H "Accept: ${3:-*/*}" -H "Authorization: Bearer $token" "$1") || code=000
    else
        code=$(curl -sSL -o "$2" -w '%{http_code}' -H "Accept: ${3:-*/*}" "$1") || code=000
    fi
    case "$code" in
        2??) ;;
        401 | 403 | 404) unauthorized "$code" "$1" ;;
        *) fail "could not download $1 (HTTP $code)" ;;
    esac
}

# release PATH: the release answer for latest or tags/<tag>, into release.json.
release() {
    if [ "$use_gh" = 1 ]; then
        gh api "repos/$repo/releases/$1" >"$tmp/release.json" || fail "gh api repos/$repo/releases/$1 failed"
    else
        get "$api/releases/$1" "$tmp/release.json" application/vnd.github+json
    fi
}

version=${TIMBRE_VERSION:-}
case "$version" in "" | v*) ;; *) version=v$version ;; esac
if [ -z "$version" ]; then
    release latest
    version=$(tr ',' '\n' <"$tmp/release.json" | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -n 1)
    [ -n "$version" ] || fail "no tag_name in the latest release answer"
elif [ -z "${TIMBRE_BASE_URL:-}" ] && [ "$use_gh" = 0 ]; then
    release "tags/$version"
fi

# Assets of a private release download only from their API URL; in the release
# answer each asset's "url" comes before its "name".
asset_url() {
    tr ',' '\n' <"$tmp/release.json" | awk -v want="$1" '
        /"url": *"[^"]*\/releases\/assets\/[0-9]+"/ { u = $0; sub(/.*"url": *"/, "", u); sub(/".*/, "", u); next }
        /"name": *"/ { n = $0; sub(/.*"name": *"/, "", n); sub(/".*/, "", n); if (n == want && u != "") { print u; exit } }'
}

fetch() {
    if [ -n "${TIMBRE_BASE_URL:-}" ]; then
        get "$TIMBRE_BASE_URL/$1" "$tmp/$1"
    elif [ "$use_gh" = 1 ]; then
        gh release download "$version" --repo "$repo" --pattern "$1" --dir "$tmp" --clobber ||
            fail "gh release download $version $1 failed"
    else
        url=$(asset_url "$1")
        [ -n "$url" ] || fail "release $version has no asset $1"
        get "$url" "$tmp/$1" application/octet-stream
    fi
}

archive="timbre-desktop-$version-$target.tar.gz"
printf 'Downloading %s\n' "$archive"
fetch "$archive"
fetch SHA256SUMS.txt

expected=$(awk -v name="$archive" '$2 == name || $2 == "*" name { print $1 }' "$tmp/SHA256SUMS.txt")
[ -n "$expected" ] || fail "$archive is not listed in SHA256SUMS.txt"
actual=$(sha256 "$tmp/$archive")
[ "$actual" = "$expected" ] || fail "SHA-256 mismatch for $archive: expected $expected, got $actual"
printf 'SHA-256 verified\n'

mkdir "$tmp/unpacked"
tar -xzf "$tmp/$archive" -C "$tmp/unpacked"
[ -f "$tmp/unpacked/timbre-desktop" ] || fail "the archive holds no timbre-desktop binary"

dir=${TIMBRE_INSTALL_DIR:-$HOME/.local/bin}
mkdir -p "$dir"
# Copy next to the target, then rename: a running client keeps its old inode.
cp "$tmp/unpacked/timbre-desktop" "$dir/.timbre-desktop.new"
chmod 755 "$dir/.timbre-desktop.new"
mv -f "$dir/.timbre-desktop.new" "$dir/timbre-desktop"
printf 'Installed %s\n' "$dir/timbre-desktop"

# desktop_exec PATH: PATH as a quoted Exec argument of the desktop entry spec.
desktop_exec() {
    printf '"%s"' "$(printf '%s' "$1" | sed -e 's/\\/\\\\/g' -e 's/["`$]/\\&/g' -e 's/%/%%/g')"
}

case "$os:${TIMBRE_NO_SHORTCUT:-}" in
    Linux:1 | Linux:true | Linux:yes) printf 'Skipped the launcher entry\n' ;;
    Linux:*)
        data=${XDG_DATA_HOME:-$HOME/.local/share}
        # Archives up to v0.1.1 carry no icon; the entry then shows a generic one.
        if [ -f "$tmp/unpacked/timbre.png" ]; then
            mkdir -p "$data/icons/hicolor/256x256/apps"
            cp "$tmp/unpacked/timbre.png" "$data/icons/hicolor/256x256/apps/timbre.png"
            chmod 644 "$data/icons/hicolor/256x256/apps/timbre.png"
            # Icon theme caches notice a new icon by the theme directory's mtime.
            touch "$data/icons/hicolor" 2>/dev/null || true
        fi
        mkdir -p "$data/applications"
        cat >"$data/applications/.timbre.desktop.new" <<ENTRY
[Desktop Entry]
Type=Application
Name=Timbre
GenericName=Music Player
Comment=Desktop client for a Timbre music server
Exec=$(desktop_exec "$dir/timbre-desktop")
Icon=timbre
Terminal=false
Categories=AudioVideo;Audio;Player;
Keywords=music;player;audio;
StartupWMClass=app.timbre.desktop
ENTRY
        mv -f "$data/applications/.timbre.desktop.new" "$data/applications/timbre.desktop"
        if command -v update-desktop-database >/dev/null 2>&1; then
            update-desktop-database "$data/applications" >/dev/null 2>&1 || true
        fi
        printf 'Added the launcher entry %s\n' "$data/applications/timbre.desktop"
        ;;
esac

# shellcheck disable=SC2016 # $PATH is printed for the user to paste.
case ":$PATH:" in
    *":$dir:"*) ;;
    *) printf '%s is not on PATH; add it, e.g.:\n  export PATH="%s:$PATH"\n' "$dir" "$dir" ;;
esac
