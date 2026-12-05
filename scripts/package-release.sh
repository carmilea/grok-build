#!/bin/sh
# Build one portable release archive with all required attribution files.
set -eu

usage() {
  echo "usage: $0 --binary PATH --version VERSION --platform NAME --output-dir DIR" >&2
  exit 2
}

binary=
version=
platform=
output_dir=
while [ "$#" -gt 0 ]; do
  case "$1" in
    --binary) binary=$2; shift 2 ;;
    --version) version=$2; shift 2 ;;
    --platform) platform=$2; shift 2 ;;
    --output-dir) output_dir=$2; shift 2 ;;
    *) usage ;;
  esac
done
[ -n "$binary" ] && [ -n "$version" ] && [ -n "$platform" ] && [ -n "$output_dir" ] || usage
[ -x "$binary" ] || { echo "error: binary is not executable: $binary" >&2; exit 1; }

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
# shellcheck source=/dev/null
. "$root/scripts/release-config.sh"

staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT INT TERM
mkdir -p "$output_dir"
cp "$binary" "$staging/gz"
cp "$binary" "$staging/grok"
cp "$root/LICENSE" "$staging/LICENSE"
cp "$root/NOTICE" "$staging/NOTICE"
cp "$root/THIRD-PARTY-NOTICES" "$staging/THIRD-PARTY-NOTICES"
cp "$root/crates/codegen/xai-grok-tools/THIRD_PARTY_NOTICES.md" "$staging/TOOLS-THIRD-PARTY-NOTICES.md"
cp "$root/third_party/NOTICE" "$staging/VENDORED-THIRD-PARTY-NOTICES"

archive="$output_dir/grokzilla-$version-$platform.tar.gz"
tar -czf "$archive" -C "$staging" \
  gz grok LICENSE NOTICE THIRD-PARTY-NOTICES \
  TOOLS-THIRD-PARTY-NOTICES.md VENDORED-THIRD-PARTY-NOTICES

# Validate the exact archive, rather than trusting the staging directory.
for required in gz grok LICENSE NOTICE THIRD-PARTY-NOTICES \
  TOOLS-THIRD-PARTY-NOTICES.md VENDORED-THIRD-PARTY-NOTICES; do
  tar -tzf "$archive" | grep -qx "$required" || {
    echo "error: $archive lacks $required" >&2
    exit 1
  }
done
echo "$archive"
