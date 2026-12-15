#!/usr/bin/env bash
set -euo pipefail

REPO="cloudboy-jh/splice"
VERSION="${SPLICE_VERSION:-latest}"
DIR="${SPLICE_DIR:-$HOME/.local/splice}"
BASE_URL="${SPLICE_BASE_URL:-https://github.com/$REPO/releases}"
FROM_SOURCE=0
NO_SETUP=0

while [ $# -gt 0 ]; do
    case "$1" in
        --from-source) FROM_SOURCE=1 ;;
        --no-setup) NO_SETUP=1 ;;
        --version) VERSION="$2"; shift ;;
        --dir) DIR="$2"; shift ;;
        --base-url) BASE_URL="$2"; shift ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
    shift
done

auth=()
if [ -n "${GH_TOKEN:-}" ]; then
    auth=(-H "Authorization: Bearer $GH_TOKEN")
fi

die() { echo "error: $*" >&2; exit 1; }

detect_target() {
    local os arch
    os=$(uname -s)
    arch=$(uname -m)
    case "$os" in
        Linux)  [ "$arch" = "x86_64" ] || die "no Linux build for $arch"; echo "x86_64-unknown-linux-gnu" ;;
        Darwin) case "$arch" in
                    arm64) echo "aarch64-apple-darwin" ;;
                    x86_64) echo "x86_64-apple-darwin" ;;
                    *) die "no macOS build for $arch" ;;
                esac ;;
        *) die "unsupported OS: $os" ;;
    esac
}

fetch() {
    local name=$1 dest=$2
    if [ -d "$BASE_URL" ]; then
        cp "$BASE_URL/$name" "$dest"
        return
    fi
    curl -fsSL "${auth[@]}" -o "$dest" "$BASE_URL/download/$TAG/$name"
}

if [ "$FROM_SOURCE" = "1" ]; then
    command -v cargo >/dev/null || die "cargo not found (https://rustup.rs)"
    cd "$(dirname "$0")"
    cargo install --path crates/splice-cli --root "$DIR" --locked --force
else
    command -v curl >/dev/null || die "curl not found"
    TAG="$VERSION"
    if [ "$VERSION" = "latest" ]; then
        [ -d "$BASE_URL" ] && die "--version is required when --base-url is a local directory"
        effective=$(curl -fsSL "${auth[@]}" -o /dev/null -w '%{url_effective}' "$BASE_URL/latest")
        TAG=$(basename "$effective")
    fi
    target=$(detect_target)
    asset="splice-$TAG-$target.tar.gz"
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    echo "downloading $asset"
    fetch "$asset" "$tmp/$asset"
    fetch checksums.txt "$tmp/checksums.txt"

    expected=$(grep -F "$asset" "$tmp/checksums.txt" | awk '{print $1}' | head -1)
    [ -n "$expected" ] || die "checksums.txt has no entry for $asset"
    if command -v sha256sum >/dev/null; then
        actual=$(sha256sum "$tmp/$asset" | awk '{print $1}')
    else
        actual=$(shasum -a 256 "$tmp/$asset" | awk '{print $1}')
    fi
    [ "$actual" = "$expected" ] || die "checksum mismatch for $asset"

    mkdir -p "$tmp/x"
    tar -xzf "$tmp/$asset" -C "$tmp/x"
    binary=$(find "$tmp/x" -type f -name splice | head -1)
    [ -n "$binary" ] || die "archive does not contain splice"
    mkdir -p "$DIR/bin"
    cp "$binary" "$DIR/bin/splice"
    chmod +x "$DIR/bin/splice"
fi

"$DIR/bin/splice" doctor
if [ "$NO_SETUP" = "0" ]; then
    "$DIR/bin/splice" setup --client auto
fi

echo
echo "installed $("$DIR/bin/splice" --version) at $DIR/bin/splice"
case ":$PATH:" in
    *":$DIR/bin:"*) ;;
    *) echo "add to PATH: $DIR/bin" ;;
esac
