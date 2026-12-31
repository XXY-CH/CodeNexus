#!/bin/sh
# Compose starts this process as PID 1 in its own cgroup namespace.
set -eu
[ "$$" = 1 ] && [ "$(cat /proc/self/cgroup)" = '0::/' ] || exit 1
base=/sys/fs/cgroup
mount -o remount,rw,nosuid,nodev,noexec "$base"
mkdir -p "$base/service" "$base/judge"
echo $$ > "$base/service/cgroup.procs"
echo '+cpu +pids +memory' > "$base/cgroup.subtree_control"
echo '+cpu +pids +memory' > "$base/judge/cgroup.subtree_control"
exec "$@"
