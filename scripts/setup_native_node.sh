#!/usr/bin/env bash
# Export the same nsjail and nine-language rootfs used by Compose as a
# tarball (or unpack directly into an install directory).
# Works identically on Linux x86_64 (GitHub Actions ubuntu-24.04) and aarch64 (Colima).
set -euo pipefail

OUTPUT_TAR=""
INSTALL_DIR=""
BASE_IMAGE="${CODENEXUS_NATIVE_BASE_IMAGE:-}"

while [ $# -gt 0 ]; do
    case "$1" in
        --output-tar)
            OUTPUT_TAR="$2"
            shift 2
            ;;
        --install-dir)
            INSTALL_DIR="$2"
            shift 2
            ;;
        *)
            echo "usage: $0 [--output-tar PATH] [--install-dir DIR]" >&2
            exit 2
            ;;
    esac
done

if [ -z "$OUTPUT_TAR" ] && [ -z "$INSTALL_DIR" ]; then
    echo "specify at least one of --output-tar or --install-dir" >&2
    exit 2
fi

build_tar() {
    local root image
    root="$(cd "$(dirname "$0")/.." && pwd)"
    image="$(docker build -q --target native --build-arg "JAIL_BASE=${BASE_IMAGE:-debian:bookworm-slim}" "$root")"
    docker run --rm --network none "$image" tar --numeric-owner -czf - -C /opt/cn-native .
}

TMP_TAR=""
if [ -n "$OUTPUT_TAR" ]; then
    mkdir -p "$(dirname "$OUTPUT_TAR")"
    build_tar > "$OUTPUT_TAR"
    TAR_SRC="$OUTPUT_TAR"
else
    TMP_TAR="$(mktemp /tmp/cn-native.XXXXXX.tar.gz)"
    trap 'rm -f "$TMP_TAR"' EXIT
    build_tar > "$TMP_TAR"
    TAR_SRC="$TMP_TAR"
fi

if [ -n "$INSTALL_DIR" ]; then
    sudo mkdir -p "$INSTALL_DIR"
    sudo tar -xzf "$TAR_SRC" -C "$INSTALL_DIR" --no-same-owner
    sudo chown -R 0:0 "$INSTALL_DIR"
    sudo chmod -R go-w "$INSTALL_DIR"
    sudo chmod 0755 "$INSTALL_DIR" "$INSTALL_DIR/root" "$INSTALL_DIR/root/tmp"
    echo "Installed native nsjail/rootfs to $INSTALL_DIR"
fi
