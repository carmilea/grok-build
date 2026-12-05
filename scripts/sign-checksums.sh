#!/bin/sh
# Hash release artifacts and sign only the public checksum manifest.
set -eu

[ "$#" -ge 1 ] || {
  echo "usage: $0 ARTIFACT [ARTIFACT ...]" >&2
  exit 2
}
command -v minisign >/dev/null 2>&1 || {
  echo "error: minisign is required to sign release checksums" >&2
  exit 1
}
[ -n "${GROKZILLA_MINISIGN_SECRET_KEY:-}" ] || {
  echo "error: GROKZILLA_MINISIGN_SECRET_KEY must name the release signing key" >&2
  exit 1
}
[ -f "$GROKZILLA_MINISIGN_SECRET_KEY" ] || {
  echo "error: release signing key file is unavailable" >&2
  exit 1
}

first_dir=$(CDPATH='' cd -- "$(dirname -- "$1")" && pwd)
manifest="$first_dir/SHA256SUMS"
: > "$manifest"
for artifact in "$@"; do
  [ -f "$artifact" ] || { echo "error: missing artifact: $artifact" >&2; exit 1; }
  dir=$(CDPATH='' cd -- "$(dirname -- "$artifact")" && pwd)
  [ "$dir" = "$first_dir" ] || {
    echo "error: all artifacts must share one directory" >&2
    exit 1
  }
  name=$(basename -- "$artifact")
  case "$name" in SHA256SUMS|SHA256SUMS.minisig) continue ;; esac
  (cd "$dir" && shasum -a 256 "$name") >> "$manifest"
done
[ -s "$manifest" ] || { echo "error: no artifacts to checksum" >&2; exit 1; }
minisign -S -s "$GROKZILLA_MINISIGN_SECRET_KEY" -m "$manifest" \
  -x "$manifest.minisig" -t "Grokzilla release checksums"
