#!/bin/sh
set -eu

repo_root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
version=v0.1.0
release_dir=$(mktemp -d "${TMPDIR:-/tmp}/tidyread-release.XXXXXX")
install_dir=$(mktemp -d "${TMPDIR:-/tmp}/tidyread-bin.XXXXXX")
trap 'rm -rf "$release_dir" "$install_dir"' EXIT INT TERM

mkdir "$release_dir/package"
cp "$repo_root/target/release/tidyread" "$release_dir/package/tidyread"
tar -czf "$release_dir/tidyread-${version}-macos-arm64.tar.gz" -C "$release_dir/package" tidyread
(cd "$release_dir" && shasum -a 256 "tidyread-${version}-macos-arm64.tar.gz" > SHA256SUMS)

TIDYREAD_VERSION="$version" \
TIDYREAD_RELEASE_BASE_URL="file://$release_dir" \
TIDYREAD_INSTALL_DIR="$install_dir" \
  "$repo_root/install.sh"

"$install_dir/tidyread" help >/dev/null
printf '%s\n' 'install smoke test passed'
