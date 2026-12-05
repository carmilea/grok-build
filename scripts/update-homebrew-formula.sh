#!/bin/sh
# Update a checked-out tap from an already downloaded macOS archive.
set -eu

[ "$#" -eq 4 ] || {
  echo "usage: $0 TAP_DIR TAG VERSION ARCHIVE" >&2
  exit 2
}
tap_dir=$1
tag=$2
version=$3
archive=$4
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
# shellcheck source=/dev/null
. "$root/scripts/release-config.sh"
[ -f "$archive" ] || { echo "error: archive not found: $archive" >&2; exit 1; }

asset=$(basename -- "$archive")
url="$GROKZILLA_RELEASES_URL/download/$tag/$asset"
sha256=$(shasum -a 256 "$archive" | awk '{print $1}')
formula="$tap_dir/Formula/$GROKZILLA_TAP_FORMULA.rb"
[ -f "$formula" ] || { echo "error: formula not found: $formula" >&2; exit 1; }

prev_version=$(sed -n 's|^  version "\(.*\)"|\1|p' "$formula" | head -1)
prev_sha=$(sed -n 's|^  sha256 "\(.*\)"|\1|p' "$formula" | head -1)
prev_revision=$(sed -n 's|^  revision \([0-9][0-9]*\)$|\1|p' "$formula" | head -1)
awk -v version="$version" -v url="$url" -v sha256="$sha256" '
  /^  version "/ { sub(/".*"/, "\"" version "\"") }
  /^  url "/ { sub(/".*"/, "\"" url "\"") }
  /^  sha256 "/ { sub(/".*"/, "\"" sha256 "\"") }
  { print }
' "$formula" > "$formula.tmp"
mv "$formula.tmp" "$formula"

# Same-version archives need a Homebrew revision to be offered as upgrades.
if [ "$prev_version" != "$version" ]; then
  awk '!/^  revision [0-9][0-9]*$/' "$formula" > "$formula.tmp"
  mv "$formula.tmp" "$formula"
elif [ "$prev_sha" != "$sha256" ]; then
  next=$(( ${prev_revision:-0} + 1 ))
  if [ -n "$prev_revision" ]; then
    awk -v next="$next" '/^  revision [0-9][0-9]*$/ {$0="  revision " next} {print}' \
      "$formula" > "$formula.tmp"
  else
    awk -v next="$next" '{print} /^  license / && !done {print "  revision " next; done=1}' \
      "$formula" > "$formula.tmp"
  fi
  mv "$formula.tmp" "$formula"
fi
if ! grep -q 'bin.install "gz"' "$formula"; then
  awk '{print} /bin\.install "grok"/ && !done {print "  bin.install \"gz\""; done=1}' \
    "$formula" > "$formula.tmp"
  mv "$formula.tmp" "$formula"
fi
awk '{gsub(/system "grok", "--version"/, "system \"gz\", \"--version\""); print}' \
  "$formula" > "$formula.tmp"
mv "$formula.tmp" "$formula"
