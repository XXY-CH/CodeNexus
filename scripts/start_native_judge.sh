#!/bin/sh
# Compose starts this process as PID 1 in its own cgroup namespace.
set -eu
if [ "$$" != 1 ] || [ "$(cat /proc/self/cgroup)" != '0::/' ] || [ ! -f /sys/fs/cgroup/cgroup.controllers ]; then
    echo 'Native judging requires PID 1 in a private cgroup v2 namespace. See docs/native-judge.md.' >&2
    exit 1
fi
base=/sys/fs/cgroup
for control in cpu.max pids.max memory.max memory.swap.max memory.oom.group memory.peak cgroup.kill; do
    if [ ! -f "$base/$control" ]; then
        echo "Native judging requires cgroups v2 with $control. See docs/native-judge.md." >&2
        exit 1
    fi
done
mount -o remount,rw,nosuid,nodev,noexec "$base"
mkdir -p "$base/service" "$base/judge"
echo $$ > "$base/service/cgroup.procs"
echo '+cpu +pids +memory' > "$base/cgroup.subtree_control"
echo '+cpu +pids +memory' > "$base/judge/cgroup.subtree_control"
exec "$@"
