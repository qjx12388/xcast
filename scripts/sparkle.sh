#!/bin/bash
# Cache only the pinned archive; callers own and must remove the returned directory.
set -euo pipefail
project_dir="$(cd "$(dirname "$0")/.." && pwd)"
cache="$project_dir/target/Sparkle-2.10.1.tar.xz"
digest=1a856d2a9edb8e628de88121d7be04cf0e2167f8641650b78fca00b14244cf27
mkdir -p "$project_dir/target"
stage="$(mktemp -d "$project_dir/target/.sparkle.XXXXXX")"
trap 'rm -rf "$stage"' EXIT
if [[ -f "$cache" ]]; then
  cp "$cache" "$stage/release.tar.xz"
else
  curl --fail --location --proto '=https' --tlsv1.2 \
    https://github.com/sparkle-project/Sparkle/releases/download/2.10.1/Sparkle-2.10.1.tar.xz \
    -o "$stage/release.tar.xz"
fi
# Verify the private snapshot that will actually be extracted, including cache hits.
echo "$digest  $stage/release.tar.xz" | shasum -a 256 -c - >&2
if [[ ! -f "$cache" ]]; then
  cp "$stage/release.tar.xz" "$stage/cache.tar.xz"
  python3 -c 'import os, sys; os.replace(sys.argv[1], sys.argv[2])' "$stage/cache.tar.xz" "$cache"
fi
tar -xf "$stage/release.tar.xz" -C "$stage"
rm "$stage/release.tar.xz"
printf '%s\n' "$stage"
trap - EXIT
