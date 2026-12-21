#!/bin/sh
set -eu

repo=${TIDYREAD_REPO:-}
version=${TIDYREAD_VERSION:-}
install_dir=${TIDYREAD_INSTALL_DIR:-"$HOME/.local/bin"}
release_base=${TIDYREAD_RELEASE_BASE_URL:-}

if [ -z "$version" ]; then
  echo "请设置固定版本的 TIDYREAD_VERSION" >&2
  echo "例如 TIDYREAD_REPO=owner/repo TIDYREAD_VERSION=v0.1.0 sh install.sh" >&2
  exit 2
fi

case "$(uname -s)" in
  Darwin) ;;
  *) echo "首期安装器只支持 macOS" >&2; exit 3 ;;
esac

case "$(uname -m)" in
  arm64) arch=arm64 ;;
  x86_64) arch=x86_64 ;;
  *) echo "不支持的 macOS 架构: $(uname -m)" >&2; exit 3 ;;
esac

if [ -z "$release_base" ]; then
  if [ -z "$repo" ]; then
    echo "请设置 TIDYREAD_REPO，或为测试设置 TIDYREAD_RELEASE_BASE_URL" >&2
    exit 2
  fi
  release_base="https://github.com/${repo}/releases/download/${version}"
fi
asset="tidyread-${version}-macos-${arch}.tar.gz"
base="$release_base"
tmp_dir=$(mktemp -d "${TMPDIR:-/tmp}/tidyread-install.XXXXXX")
trap 'rm -rf "$tmp_dir"' EXIT INT TERM

curl --fail --location --silent --show-error --output "$tmp_dir/$asset" "$base/$asset"
curl --fail --location --silent --show-error --output "$tmp_dir/SHA256SUMS" "$base/SHA256SUMS"

expected=$(awk -v asset="$asset" '$2 == asset || $2 == "*" asset {print $1; exit}' "$tmp_dir/SHA256SUMS")
[ -n "$expected" ] || { echo "校验文件中没有 $asset" >&2; exit 4; }
actual=$(shasum -a 256 "$tmp_dir/$asset" | awk '{print $1}')
[ "$expected" = "$actual" ] || { echo "SHA-256 校验失败" >&2; exit 4; }

mkdir -p "$install_dir"
tar -xzf "$tmp_dir/$asset" -C "$tmp_dir"
install -m 0755 "$tmp_dir/tidyread" "$install_dir/tidyread"
echo "已安装 $install_dir/tidyread"
