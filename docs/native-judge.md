# Linux 原生 nsjail 判题复验

选择 `CODENEXUS_JUDGE_BACKEND=nsjail` 后，当前原生执行范围是 Python 3、C11、C++17、C++20 标准输入输出（未验收的其余语言不可达代码已移除；所有 9 种语言在默认 Docker 路径下均已启用 Linux cgroups v2 CPU 增量判限与 `cpu_time_us` 记账）。文件 I/O、Checker 和 Interactor 走默认 Docker 路径。缺配置、探测失败、cgroup 控制器或计量缺失均返回基础设施错误。

## 计量和隔离

- **CPU 判限**。每例创建独立 cgroup v2 子组。启动器在 exec 前加入该组，经 nsjail `--pass_fd` 向监督进程传入只读 `cpu.stat`。监督进程在编译完成、fork 前取 `usage_usec` 基线，子进程立即关闭描述符。监督进程每次 waitpid 后读取差值，包括观察到退出时的最后一次。差值达到题目时限即判 TLE，读取失败或计数回退按基础设施错误处理。该差值包括此期间选手及后代、监督进程和 nsjail 的 CPU 开销。轮询等待上限为 5 ms，实际超调还受调度和内核记账精度影响。
- **CPU 观测**。`cpu_time_us` 为组清空后的 `usage_usec` 总值，额外计入 nsjail、Python 启动、编译及收尾开销，可大于题目时限。`cpu.max=100000 100000` 限制平均 CPU 带宽为一个核。
- **墙钟保护**。原生与默认 Docker（cgroups v2）监督进程均采用 `3 × 题目时限 + 500 ms` 墙钟保护与题目时限 CPU 增量判限。`learner_wall_ms` 从 fork 前计至观察到退出或超时。编译失败、输出超限、OOM 或 stderr 满额时可能缺少该值。nsjail 的外层时限为墙钟预算向上取整至秒再加 1 秒，worker 命令超时为墙钟预算加 3 秒。最大题目时限 10 秒对应 30.5、32 和 33.5 秒。编译型语言 Samples 请求窗口为 75 秒，Docker 解释型语言为 45 秒，原生 Python 保持 35 秒，网关 POST 代理窗口为 80 秒。老旧 cgroup v1 宿主机自动回退至原题目墙钟时限。
- `memory.max` 覆盖整组，禁用 swap，`memory.peak` 提供峰值，`memory.events` 的 `oom_kill` 用于判断 OOM。`pids.max=8`。结束时通过 `cgroup.kill` 清理，等待组为空后读取计量并删除子组。
- nsjail 使用只读专用 rootfs、每例 4 MiB 私有 `/tmp`、UID/GID 65534、独立 PID 和网络命名空间，关闭回环接口和 procfs。内置 Kafel 白名单允许 Python 启动、fork、管道和 wait4 等调用，禁止 socket 和 kill。监督进程作为 PID 1 退出时由内核终止其余进程。宿主从组外读取计量。
- 由节点管理员提供可信工具链。nsjail、rootfs 标记、Python 可执行文件、tmp 挂载点和上级目录必须由 root 持有，组和其他用户不可写。使用规范绝对路径，rootfs 内禁止嵌套挂载。标记用于识别专用目录，工具链内容和动态库完整性由部署方保证。进程清空环境，动态依赖需通过系统库路径、静态链接或受保护的 RPATH 解析。

## 语言 rootfs 配置

当前原生后端只支持 Python 3 与 GCC（C11/C++17/C++20）。变量要求指向 root 持有、组和其他用户不可写的规范绝对路径，可共用同一 bookworm rootfs（由 `scripts/setup_native_node.sh` 自动装配）。每个 rootfs 需包含 `0755` 权限的 `/tmp` 目录、`/dev/null` 挂载目标与内容为 `v1` 的根目录标记文件。

| 环境变量 | 必需工具路径 | 标记文件 |
| --- | --- | --- |
| `CODENEXUS_NATIVE_ROOTFS` | `/usr/bin/python3`、Python 3.11 标准库与动态库 | `.codenexus-python3` |
| `CODENEXUS_NATIVE_GCC_ROOTFS` | `/usr/bin/python3`、`/usr/bin/gcc`、`/usr/bin/g++`、C/C++ headers、`libstdc++`、`libgcc` 与运行时动态库 | `.codenexus-gcc` |

编译器及其辅助进程、解释器和用户产物都在 nsjail/cgroup 中运行。标准 I/O 是唯一支持的模式。rootfs 不应含嵌套挂载。动态依赖必须能从 jail 内的系统库路径或受保护的 RPATH 解析。工具链内容和版本由节点管理员固定，部署后运行 codenexus-worker --check-sandbox。只有通过该探测、runner 测试和 PostgreSQL Worker/Samples 复验的语言才可在配置层启用。

## 临时节点与 CI 装配

可直接运行 [scripts/setup_native_node.sh](../scripts/setup_native_node.sh) 在任意 Linux `x86_64`（如 GitHub Actions `ubuntu-24.04`）或 `aarch64`（如 Colima Ubuntu 24.04）节点上通过 `public.ecr.aws/docker/library/debian:bookworm-slim` 构建固定版本 `nsjail d86985b`、`kafel df38168` 与 Python 3.11 + GCC 12 rootfs：

```bash
bash scripts/setup_native_node.sh --install-dir /opt/cn-native
```

编译 worker 和测试程序。在同一个 shell 内运行下面的临时 systemd 服务，使 worker 进程位于独立叶子组，父组可向每例分配 cpu、memory、pids。服务结束后 systemd 回收本次委派。

```bash
cargo build --locked -p codenexus-core --bin codenexus-worker
suite=$(cargo test --locked -p codenexus-core --lib --no-run --message-format=json |
  python3 -c 'import json,sys; print(next(x["executable"] for x in map(json.loads,sys.stdin) if x.get("executable") and x["profile"]["test"]))')
target_dir=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
sudo install -m755 "$target_dir/debug/codenexus-worker" "$node/worker"
sudo install -m755 "$suite" "$node/tests"
sudo systemd-run --quiet --pipe --wait --collect -p Delegate=yes --working-directory="$node" /bin/bash -se <<'CHECK'
export CODENEXUS_JUDGE_BACKEND=nsjail
export CODENEXUS_NSJAIL=$PWD/nsjail
export CODENEXUS_NATIVE_ROOTFS=$PWD/root
export CODENEXUS_CGROUP_ROOT=/sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)
mkdir "$CODENEXUS_CGROUP_ROOT/worker"
echo $$ > "$CODENEXUS_CGROUP_ROOT/worker/cgroup.procs"
echo '+cpu +memory +pids' > "$CODENEXUS_CGROUP_ROOT/cgroup.subtree_control"
./worker --check-sandbox
for key in CODENEXUS_NSJAIL CODENEXUS_NATIVE_ROOTFS CODENEXUS_CGROUP_ROOT
do
    if env -u "$key" ./worker --check-sandbox; then exit 1; fi
done
if CODENEXUS_NATIVE_ROOTFS=/ ./worker --check-sandbox; then exit 1; fi
./tests --include-ignored runtime::runner::native:: --skip native_calibration
./tests --ignored native_calibration --test-threads=1 --nocapture
if compgen -G "$CODENEXUS_CGROUP_ROOT/cnx-*"; then exit 1; fi
CHECK
```

成功时 Python 和 GCC 探测均通过，随后四次负向检查分别报告缺少路径或非法根目录，原生测试全部通过，服务退出码为 0。可用 `sudo rm -r -- "$node"` 删除本次临时工具链和测试程序。

## PostgreSQL 与样例服务复验

另用本机回环 PostgreSQL 16、可创建临时库的测试账号及 `psql`。构建 `codenexus-init`、`codenexus-worker` 和 `codenexus-samples`，传入 PGUSER、PGPASSWORD 和 PGPORT。在同一个已配置好 nsjail、rootfs 和 cgroup 路径的服务中运行 scripts/verify_native.py。脚本调用真实 Worker 领取 Python 与三种 GCC 任务，验证双用例正常执行、编译诊断、CPU/墙钟超时、资源计量和租约释放，再通过 HTTP 验证 Python 与三种 GCC Samples。脚本还将 Python 样例题时限设为 10 秒，提交 40 秒睡眠程序，要求服务在约 30.5 秒返回 TLE，且在 Samples 的 35 秒请求截止前收到 HTTP 200。客户端超时设为 40 秒。退出时删除临时库。

## 2026-12-29 双限标定（最新代码复跑）

在 Colima Linux arm64 4 vCPU 节点使用 `scripts/setup_native_node.sh` 生成的 rootfs 复跑 `native_calibration`，固定题目时限 125 ms、墙钟保护 875 ms、内存 64 MiB。每批一次提交 100 个用例，依次使用 1 个和 8 个执行线程。两组使用相同的 Python 参考程序，以 `time.process_time_ns()` 控制忙循环目标，输入 100 ms（0.8×）或 150 ms（1.2×），预期输出 `ok`。

| 并发 | 目标 CPU | 通过 | TLE | 本地排队 p95 (ms) | 整组 CPU p95 (µs) | 选手墙钟 p95 (ms) | 吞吐 (例/s) |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 100 ms | 100 | 0 | 11915 | 119535 | 101 | 7.91 |
| 1 | 150 ms | 0 | 100 | 14403 | 148038 | 131 | 6.53 |
| 8 | 100 ms | 100 | 0 | 5437 | 118326 | 498 | 16.64 |
| 8 | 150 ms | 0 | 100 | 6426 | 142727 | 587 | 13.97 |

两个负载下参考解 TLE 率和超限解误通过率均为 **0/100（合计 0/200）**。完整测试耗时 41.74 秒，结束后委派目录残留用例组为 0。

同节点对默认 Docker 路径运行 `docker_dual_limits_and_cpu_accounting` 与 `docker_calibration`（题目时限 250 ms、墙钟保护 1250 ms）：0.8×（200 ms）`20/20` AC（`cpu_p95=204313 µs`, `wall_p95=202 ms`），1.2×（300 ms）`20/20` TLE（`cpu_p95=256610 µs`, `wall_p95=255 ms`）；`verify_native.py` 忙循环 TLE、短睡眠通过、长睡眠 TLE 的选手墙钟分别为 `253`、`602`、`1250 ms`，Samples 10s 限超截止期在 `30.54s < 35s` 返回 HTTP 200 TLE。
