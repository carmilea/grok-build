#!/bin/sh
# Locally verifiable stage 0b release checks; no repository or network writes.
set -eu

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
# shellcheck source=/dev/null
. ./scripts/release-config.sh

static_only=false
binary=
if [ "${1:-}" = "--static" ]; then
  static_only=true
  shift
fi
if [ "${1:-}" = "--binary" ]; then
  binary=$2
  shift 2
fi
[ "$#" -eq 0 ] || { echo "usage: $0 [--static] [--binary PATH]" >&2; exit 2; }

for file in LICENSE NOTICE THIRD-PARTY-NOTICES \
  crates/codegen/xai-grok-tools/THIRD_PARTY_NOTICES.md third_party/NOTICE; do
  [ -s "$file" ] || { echo "missing release notice: $file" >&2; exit 1; }
done
grep -q 'Copyright 2023-2026 SpaceXAI' NOTICE
grep -q 'Files in this distribution have been modified' NOTICE
grep -q 'Apache License' LICENSE

expected="# BEGIN GENERATED release defaults (checked by scripts/check-release.sh)
GROKZILLA_OWNER=$GROKZILLA_OWNER
GROKZILLA_RELEASE_REPO_NAME=$GROKZILLA_RELEASE_REPO_NAME
# END GENERATED release defaults"
actual=$(sed -n '/^# BEGIN GENERATED release defaults/,/^# END GENERATED release defaults/p' install.sh)
[ "$actual" = "$expected" ] || {
  echo "install.sh release defaults differ from packaging/release.env" >&2
  exit 1
}

# Runtime and automation addresses must be derived from the shared file.
if grep -nE 'carmilea/(grok-build|homebrew-grok)' \
  .github/workflows/release.yml install.sh \
  crates/codegen/xai-grok-update/src/auto_update.rs packaging/nfpm.yaml; then
  echo "hard-coded release location outside packaging/release.env" >&2
  exit 1
fi
grep -q 'workflow_dispatch:' .github/workflows/release.yml
grep -q 'secrets.MINISIGN_SECRET_KEY' .github/workflows/release.yml
grep -q 'vars.MINISIGN_PUBLIC_KEY' .github/workflows/release.yml
grep -q 'SHA256SUMS.minisig' .github/workflows/release.yml
grep -q 'env!("GROKZILLA_RELEASES_API")' \
  crates/codegen/xai-grok-update/src/auto_update.rs

[ "$GROKZILLA_REPOSITORY" = "carmilea/grokzilla" ]
bash -c '. ./scripts/release-config.sh; [ "$GROKZILLA_REPOSITORY" = "carmilea/grokzilla" ]'

[ "$(./scripts/release-version.sh fork-1.1.0)" = 1.1.0 ]

[ "$(./scripts/release-version.sh fork-1.2.0-aliases-removed)" = 1.2.0 ]
[ "$(./scripts/release-version.sh --features fork-1.2.0-aliases-removed)" = \
  '--features config-aliases-removed' ]
[ -z "$(./scripts/release-version.sh --features fork-1.1.0)" ]

if command -v shellcheck >/dev/null 2>&1; then
  shellcheck install.sh scripts/release-config.sh scripts/package-release.sh \
    scripts/sign-checksums.sh scripts/update-homebrew-formula.sh \
    scripts/check-release.sh scripts/release-version.sh
fi

if [ -n "$binary" ]; then
  [ -x "$binary" ] || { echo "binary is not executable: $binary" >&2; exit 1; }
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT INT TERM
  archive=$(./scripts/package-release.sh --binary "$binary" --version 0.0.0-test \
    --platform local-check --output-dir "$tmp")
  "$binary" notices > "$tmp/notices.txt"
  for text in 'Apache License' 'Copyright 2023-2026 SpaceXAI' \
    'Files in this distribution have been modified' 'Third-Party Notices' \
    'Third-party notices — vendored crates under third_party/'; do
    grep -Fq "$text" "$tmp/notices.txt"
  done
  for required in gz grok LICENSE NOTICE THIRD-PARTY-NOTICES \
    TOOLS-THIRD-PARTY-NOTICES.md VENDORED-THIRD-PARTY-NOTICES; do
    tar -tzf "$archive" | grep -qx "$required"
  done
elif [ "$static_only" = false ]; then
  echo "static checks passed (supply --binary PATH to validate an archive and gz notices)"
else
  echo "static release checks passed"
fi
