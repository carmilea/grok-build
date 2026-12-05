#!/bin/sh
# Resolve public artifact branding and the second-release compatibility switch.
set -eu

mode=version
if [ "${1:-}" = "--features" ]; then
  mode=features
  shift
fi
[ "$#" -eq 1 ] || { echo "usage: $0 [--features] TAG" >&2; exit 2; }
tag=$1

case "$tag" in
  fork-*-aliases-removed)
    if [ "$mode" = features ]; then
      printf '%s\n' '--features config-aliases-removed'
    else
      version=${tag#fork-}
      printf '%s\n' "${version%-aliases-removed}"
    fi
    ;;
  fork-*)
    if [ "$mode" = version ]; then
      printf '%s\n' "${tag#fork-}"
    fi
    ;;
  *)
    if [ "$mode" = version ]; then
      sed -n 's/^version = "\(.*\)"/\1-s/p' crates/codegen/xai-grok-shell/Cargo.toml | head -1
    fi
    ;;
esac
