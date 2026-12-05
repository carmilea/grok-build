#!/bin/sh
# install.sh — fetch and install the latest Grokzilla release binary as `gz`.
#
#   Fetch this repository's install.sh and pipe it to sh.
#
# Honors GROK_INSTALL_DIR to override the install location (default
# $HOME/.local/bin). No sudo; installs a single user-owned binary.
set -eu

# BEGIN GENERATED release defaults (checked by scripts/check-release.sh)
GROKZILLA_OWNER=carmilea
GROKZILLA_RELEASE_REPO_NAME=grok-build
# END GENERATED release defaults
REPO="$GROKZILLA_OWNER/$GROKZILLA_RELEASE_REPO_NAME"
INSTALL_DIR="${GROK_INSTALL_DIR:-$HOME/.local/bin}"

err() {
  echo "error: $*" >&2
  exit 1
}

# ---- detect platform --------------------------------------------------------

os_raw="$(uname -s)"
case "$os_raw" in
  Linux) os="linux" ;;
  Darwin) os="macos" ;;
  *) err "unsupported OS '$os_raw'; Grokzilla ships Linux and macOS builds only" ;;
esac

arch_raw="$(uname -m)"
if [ "$os" = "macos" ]; then
  case "$arch_raw" in
    arm64) asset_os="macos-arm64" ;;
    *)
      err "no Intel macOS build yet (uname -m: $arch_raw); use the Linux tarball \
in a Linux VM, or build from source with 'make build'"
      ;;
  esac
else
  case "$arch_raw" in
    x86_64 | amd64) asset_os="linux-x86_64" ;;
    *) err "unsupported Linux arch '$arch_raw'; only x86_64 is built" ;;
  esac
fi

# ---- resolve latest release --------------------------------------------------

# The tag carries a fourth component — the fork iteration counter, e.g.
# `fork-1.0.45.1` — but assets mirror the three-component crate version with a
# `-s` suffix: `grokzilla-1.0.45-s-macos-arm64.tar.gz` (PATCH.md §3 step 8). Deriving
# the filename by stripping `fork-` alone yielded `grok-1.0.45.1-s-...`, which
# 404s when the iteration component leaks into the asset. Read the release
# metadata instead, so a naming change can never silently break the installer.

release_json=""
if command -v gh >/dev/null 2>&1; then
  release_json="$(gh release view --repo "$REPO" --json tagName,assets 2>/dev/null || true)"
fi
if [ -z "$release_json" ]; then
  command -v curl >/dev/null 2>&1 || err "need 'gh' or 'curl' to resolve the latest release"
  release_json="$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" || true)"
fi
[ -n "$release_json" ] || err "could not reach the release API for $REPO"

# `tag_name` is the REST shape, `tagName` the gh --json shape.
version="$(echo "$release_json" \
  | grep -o '"tag_*[Nn]ame": *"[^"]*"' | head -1 \
  | sed -E 's/.*: *"([^"]+)"$/\1/' || true)"
[ -n "$version" ] || err "could not resolve latest release tag for $REPO"

# Strip `fork-` and the optional fourth (iteration) component. Used for the
# closing message, and to rebuild the asset name if the metadata lookup fails.
fork_version="$(echo "$version" | sed -E 's/^fork-//; s/^([0-9]+\.[0-9]+\.[0-9]+)\.[0-9]+$/\1/')-s"

asset="$(echo "$release_json" \
  | grep -o "\"[A-Za-z0-9._-]*-${asset_os}\.tar\.gz\"" | tr -d '"' | head -1 || true)"
[ -n "$asset" ] || asset="grokzilla-${fork_version}-${asset_os}.tar.gz"
base_url="https://github.com/$REPO/releases/download/$version"
url="$base_url/$asset"

# ---- download & verify --------------------------------------------------------

tmpdir="$(mktemp -d)"
trap 'rm -rf "$tmpdir"' EXIT INT TERM

echo "downloading $asset ($version)..." >&2
if command -v curl >/dev/null 2>&1; then
  curl -fsSL "$url" -o "$tmpdir/$asset" || err "download failed: $url"
elif command -v wget >/dev/null 2>&1; then
  wget -q "$url" -O "$tmpdir/$asset" || err "download failed: $url"
else
  err "need 'curl' or 'wget' to download $asset"
fi

fetch_file() {
  remote_url=$1
  destination=$2
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$remote_url" -o "$destination"
  elif command -v wget >/dev/null 2>&1; then
    wget -q "$remote_url" -O "$destination"
  else
    return 1
  fi
}

# Always verify the archive digest. If a public minisign key is supplied, also
# verify the signed checksum manifest before trusting it.
fetch_file "$base_url/SHA256SUMS" "$tmpdir/SHA256SUMS" \
  || err "could not download SHA256SUMS for $version"
if [ -n "${GROKZILLA_MINISIGN_PUBLIC_KEY:-}" ]; then
  command -v minisign >/dev/null 2>&1 \
    || err "minisign is required when GROKZILLA_MINISIGN_PUBLIC_KEY is set"
  fetch_file "$base_url/SHA256SUMS.minisig" "$tmpdir/SHA256SUMS.minisig" \
    || err "could not download SHA256SUMS.minisig for $version"
  printf '%s\n' "$GROKZILLA_MINISIGN_PUBLIC_KEY" > "$tmpdir/release.pub"
  minisign -V -P "$(cat "$tmpdir/release.pub")" \
    -m "$tmpdir/SHA256SUMS" -x "$tmpdir/SHA256SUMS.minisig" \
    || err "release checksum signature verification failed"
fi
expected_sha="$(awk -v asset="$asset" '$2 == asset {print $1}' "$tmpdir/SHA256SUMS")"
[ -n "$expected_sha" ] || err "SHA256SUMS has no entry for $asset"
if command -v shasum >/dev/null 2>&1; then
  actual_sha="$(shasum -a 256 "$tmpdir/$asset" | awk '{print $1}')"
else
  actual_sha="$(sha256sum "$tmpdir/$asset" | awk '{print $1}')"
fi
[ "$actual_sha" = "$expected_sha" ] || err "checksum mismatch for $asset"

tar -tzf "$tmpdir/$asset" 2>/dev/null | grep -qx gz \
  || err "downloaded tarball does not contain a 'gz' binary; aborting"

tar -xzf "$tmpdir/$asset" -C "$tmpdir" gz

# ---- install ------------------------------------------------------------------

mkdir -p "$INSTALL_DIR"
install_path="$INSTALL_DIR/gz"
cp "$tmpdir/gz" "$install_path"
chmod +x "$install_path"

echo "installed Grokzilla $fork_version as gz -> $install_path" >&2

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *)
    echo "" >&2
    echo "note: $INSTALL_DIR is not on your PATH. Add it, e.g.:" >&2
    echo "  export PATH=\"$INSTALL_DIR:\$PATH\"" >&2
    ;;
esac
