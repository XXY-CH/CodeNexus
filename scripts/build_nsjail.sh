#!/usr/bin/env bash
set -euo pipefail
MULTIARCH="$(gcc -print-multiarch)"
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
