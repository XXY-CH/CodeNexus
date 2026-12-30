#!/usr/bin/env bash
# Build a pinned Debian bookworm nsjail + Python 3.11 + GCC 12 native rootfs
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

if [ -z "$BASE_IMAGE" ]; then
    for candidate in \
        mirror.gcr.io/library/debian:bookworm-slim \
        debian:bookworm-slim \
        public.ecr.aws/docker/library/debian:bookworm-slim; do
        if docker image inspect "$candidate" >/dev/null 2>&1 || docker pull "$candidate" >&2; then
            BASE_IMAGE="$candidate"
            break
        fi
    done
    if [ -z "$BASE_IMAGE" ]; then
        echo "failed to pull debian:bookworm-slim from any registry mirror" >&2
        exit 1
    fi
fi

build_tar() {
    docker run --rm -i "$BASE_IMAGE" bash -se <<'BUILD'
set -euo pipefail
exec 3>&1 1>&2

export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -qy --no-install-recommends \
    ca-certificates curl build-essential flex bison \
    libprotobuf-dev protobuf-compiler pkg-config libnl-route-3-dev \
    python3 patchelf gcc g++ binutils

ARCH="$(uname -m)"
case "$ARCH" in
    x86_64)
        MULTIARCH="x86_64-linux-gnu"
        LD_SRC="/lib64/ld-linux-x86-64.so.2"
        LD_DST="lib64/ld-linux-x86-64.so.2"
        ;;
    aarch64)
        MULTIARCH="aarch64-linux-gnu"
        LD_SRC="/lib/ld-linux-aarch64.so.1"
        LD_DST="lib/ld-linux-aarch64.so.1"
        ;;
    *)
        echo "unsupported architecture: $ARCH" >&2
        exit 1
        ;;
esac

mkdir -p /build /fixture
cd /build
curl --retry 3 --retry-all-errors -fsSL \
    https://codeload.github.com/google/nsjail/tar.gz/d86985bdfbf28669d56418ca09d99d994df70885 \
    -o /tmp/nsjail.tgz
curl --retry 3 --retry-all-errors -fsSL \
    https://codeload.github.com/google/kafel/tar.gz/df38168919485d6dbc51cf69f440f08ef72d7fc8 \
    -o /tmp/kafel.tgz
tar xzf /tmp/nsjail.tgz --strip-components=1
tar xzf /tmp/kafel.tgz --strip-components=1 -C kafel
make -j"$(nproc)"

cd /fixture
cp /build/nsjail .
for lib in /lib/"$MULTIARCH"/libprotobuf.so.32 \
           /usr/lib/"$MULTIARCH"/libprotobuf.so.32 \
           /lib/"$MULTIARCH"/libnl-route-3.so.200 \
           /usr/lib/"$MULTIARCH"/libnl-route-3.so.200 \
           /lib/"$MULTIARCH"/libnl-3.so.200 \
           /usr/lib/"$MULTIARCH"/libnl-3.so.200; do
    if [ -e "$lib" ]; then
        cp -L "$lib" .
    fi
done
patchelf --set-rpath '$ORIGIN' nsjail

# Assemble dedicated read-only rootfs for Python 3.11 + GCC 12 (C11/C++17/C++20).
# native.rs requires canonical root-owned non-symlink directories and tool binaries.
mkdir -p root/usr/bin root/usr/lib root/usr/include root/tmp root/dev
mkdir -p "root/lib/$MULTIARCH" "root/usr/lib/$MULTIARCH" "root/$(dirname "$LD_DST")"

cp -L /usr/bin/python3 root/usr/bin/python3
cp -L /usr/bin/gcc root/usr/bin/gcc
cp -L /usr/bin/g++ root/usr/bin/g++
for tool in as ld ld.bfd ar nm strip; do
    if [ -x "/usr/bin/$tool" ]; then
        cp -L "/usr/bin/$tool" "root/usr/bin/$tool"
    fi
done

cp -a /usr/lib/python3.11 root/usr/lib/
if [ -d /usr/lib/python3 ]; then
    cp -a /usr/lib/python3 root/usr/lib/
fi
cp -a /usr/lib/gcc root/usr/lib/
if [ -d /usr/libexec/gcc ]; then
    mkdir -p root/usr/libexec
    cp -a /usr/libexec/gcc root/usr/libexec/
fi
cp -a /usr/include/. root/usr/include/

# Copy runtime/toolchain shared libraries and CRT objects without broken absolute symlinks.
cp -L "$LD_SRC" "root/$LD_DST"
cp -a "/usr/lib/$MULTIARCH/." "root/usr/lib/$MULTIARCH/"
if [ -d "/lib/$MULTIARCH" ] && [ ! -L "/lib/$MULTIARCH" ]; then
    cp -a "/lib/$MULTIARCH/." "root/lib/$MULTIARCH/"
fi
# Convert any absolute symlinks under root/ into relative symlinks inside root/.
python3 - <<'FIXLINKS'
import os
root = "/fixture/root"
for dirpath, dirnames, filenames in os.walk(root):
    for name in filenames + dirnames:
        full = os.path.join(dirpath, name)
        if not os.path.islink(full):
            continue
        target = os.readlink(full)
        if target.startswith("/"):
            in_root = os.path.join(root, target.lstrip("/"))
            if os.path.exists(in_root):
                rel = os.path.relpath(in_root, dirpath)
                os.unlink(full)
                os.symlink(rel, full)
            else:
                os.unlink(full)
FIXLINKS

# Guarantee /lib/$MULTIARCH has core libc/libm/libstdc++/libgcc runtime libraries.
for lib in libc.so.6 libm.so.6 libgcc_s.so.1 libstdc++.so.6 libexpat.so.1 libz.so.1 libffi.so.8; do
    if [ ! -e "root/lib/$MULTIARCH/$lib" ] && [ -e "root/usr/lib/$MULTIARCH/$lib" ]; then
        cp -L "root/usr/lib/$MULTIARCH/$lib" "root/lib/$MULTIARCH/$lib"
    fi
done

touch root/dev/null
printf 'v1\n' > root/.codenexus-python3
printf 'v1\n' > root/.codenexus-gcc

chown -R 0:0 /fixture
chmod -R go-w /fixture
chmod 0755 /fixture /fixture/root /fixture/root/tmp
chmod 0644 /fixture/root/dev/null /fixture/root/.codenexus-python3 /fixture/root/.codenexus-gcc

tar --numeric-owner -czf - -C /fixture . >&3
BUILD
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
