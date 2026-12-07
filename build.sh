#!/bin/bash
set -euo pipefail
src="$(cd "$(dirname "$0")" && pwd)"
cd "$src"
build="${CARGO_TARGET_DIR:-$src/target}"
export CARGO_TARGET_DIR="$build" MACOSX_DEPLOYMENT_TARGET=14.0
cargo build --release --locked "$@"
work="$(mktemp -d "${TMPDIR:-/tmp}/codex-tabs-bundle.XXXXXX")"
trap 'rm -rf "$work"' EXIT
stage="$work/Codex Tabs.app"
mkdir -p "$stage/Contents/MacOS" "$stage/Contents/Resources"
cp "$build/release/codex-tabs" "$stage/Contents/MacOS/CodexTabs"
cp Info.plist "$stage/Contents/Info.plist"
cp CodexTabs.icns LICENSE libc-LICENSE "$stage/Contents/Resources/"
cp -R ui "$stage/Contents/Resources/ui"
codesign --force --sign - "$stage"
out="$src/dist/Codex Tabs.app"
mkdir -p "$out"
rsync -a --delete --checksum "$stage/" "$out/"
codesign --verify --strict "$out"
printf 'Built %s\n' "$out"
