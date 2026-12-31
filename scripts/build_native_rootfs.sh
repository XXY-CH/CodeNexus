#!/usr/bin/env bash
# Assemble a dedicated immutable filesystem from the clean toolchain stage.
set -euo pipefail
root=/fixture/root
mkdir -p "$root"/{tmp,dev,etc,usr/{bin,share}}
cd "$root"
ln -s usr/bin bin
ln -s usr/lib lib
if [ -d /lib64 ]; then ln -s usr/lib64 lib64; fi
for dir in /usr/lib /usr/lib64 /usr/libexec /usr/include /usr/share/go-* /usr/share/nodejs /usr/share/zoneinfo /etc/java-21-openjdk; do
    if [ -d "$dir" ]; then cp -a "$dir" "./$dir"; fi
done
for tool in python3 gcc g++ cc as ld ld.bfd ar nm strip node pypy3 rustc; do
    cp -L "/usr/bin/$tool" usr/bin/
done
for tool in java javac go; do
    ln -sfnr ".$(readlink -f "/usr/bin/$tool")" "usr/bin/$tool"
done
for device in null urandom; do touch "dev/$device"; done
for marker in python3 gcc full; do printf 'v1\n' > ".codenexus-$marker"; done
# Canonical paths must stay inside the jail, including the JDK configuration.
python3 - <<'FIXLINKS'
from pathlib import Path
import os
root = Path.cwd()
for folder, dirs, files in os.walk(root):
    for name in dirs + files:
        path = Path(folder, name)
        if path.is_symlink() and path.readlink().is_absolute():
            target = root / path.readlink().relative_to('/')
            path.unlink()
            path.symlink_to(os.path.relpath(target, folder))
FIXLINKS
chown -R 0:0 /fixture
chmod -R go-w,a-s /fixture
chmod 0755 /fixture "$root" tmp
