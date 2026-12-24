#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 2 ]]; then
  echo "Usage: bash scripts/package-release.sh TARGET OUTPUT_DIR" >&2
  exit 2
fi

target=$1
output_dir=$2
case "$target" in
  x86_64-unknown-linux-musl|aarch64-unknown-linux-musl) ;;
  x86_64-apple-darwin|aarch64-apple-darwin)
    export MACOSX_DEPLOYMENT_TARGET=11.0
    ;;
  *)
    echo "Unsupported release target: $target" >&2
    exit 2
    ;;
esac

target_dir=${CARGO_TARGET_DIR:-target}
cargo build --locked --release --bin chappai --target "$target" --target-dir "$target_dir"
binary="$target_dir/$target/release/chappai"
version_output=$("$binary" --version)
version=${version_output#chappai }
if [[ ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.+-]+)?$ ]]; then
  echo "Unexpected version: $version_output" >&2
  exit 1
fi

mkdir -p -- "$output_dir"
stage=$(mktemp -d "$output_dir/.stage.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT

name="chappai-$version-$target"
mkdir "$stage/$name"
install -m 755 "$binary" "$stage/$name/chappai"
install -m 644 LICENSE README.md "$stage/$name"

"$stage/$name/chappai" --data-dir "$stage/data" skill install --path "$stage/skills"
cmp skills/chappai-setup/SKILL.md "$stage/skills/chappai-setup/SKILL.md"

# Prevent macOS tar from adding AppleDouble metadata to the archive.
COPYFILE_DISABLE=1 tar -czf "$stage/$name.tar.gz" -C "$stage" "$name"
mv -- "$stage/$name.tar.gz" "$output_dir/$name.tar.gz"
