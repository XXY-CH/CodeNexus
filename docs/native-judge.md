# Linux 原生 nsjail 判题复验

选择 CODENEXUS_JUDGE_BACKEND=nsjail 后，当前可配置范围是 Python、C11、C++17、C++20 标准输入输出。既有 Colima Linux ARM64 记录包含这些语言的 Worker/Samples 实测，本轮没有重跑该套件。Java、Go、Rust、Node.js、PyPy3 的实现尚未通过真实 Worker/Samples 验收，配置层保持关闭，不能启用或视为已支持。文件 I/O、Checker 和 Interactor 不在原生覆盖范围内。缺配置、探测失败、cgroup 控制器或计量缺失均返回基础设施错误。

## 计量和隔离

- **CPU 判限**。每例创建独立 cgroup v2 子组。启动器在 exec 前加入该组，经 nsjail `--pass_fd` 向监督进程传入只读 `cpu.stat`。监督进程在编译完成、fork 前取 `usage_usec` 基线，子进程立即关闭描述符。监督进程每次 waitpid 后读取差值，包括观察到退出时的最后一次。差值达到题目时限即判 TLE，读取失败或计数回退按基础设施错误处理。该差值包括此期间选手及后代、监督进程和 nsjail 的 CPU 开销。轮询等待上限为 5 ms，实际超调还受调度和内核记账精度影响。
- **CPU 观测**。`cpu_time_us` 为组清空后的 `usage_usec` 总值，额外计入 nsjail、Python 启动、编译及收尾开销，可大于题目时限。`cpu.max=100000 100000` 限制平均 CPU 带宽为一个核。
- **墙钟保护**。原生监督进程读取源码前启动 `3 × 题目时限 + 500 ms` 的墙钟保护，包含选手程序启动和执行。`learner_wall_ms` 从 fork 前计至观察到退出或超时。编译失败、输出超限、OOM 或 stderr 满额时可能缺少该值。nsjail 的外层时限为墙钟预算向上取整至秒再加 1 秒，worker 命令超时为墙钟预算加 3 秒。最大题目时限 10 秒对应 30.5、32 和 33.5 秒。GCC Samples 请求窗口为 75 秒，网关 POST 代理窗口为 80 秒，供独立编译和执行并留出准备及持久化时间。Docker 路径按原题目墙钟时限执行。
- `memory.max` 覆盖整组，禁用 swap，`memory.peak` 提供峰值，`memory.events` 的 `oom_kill` 用于判断 OOM。`pids.max=8`。结束时通过 `cgroup.kill` 清理，等待组为空后读取计量并删除子组。
- nsjail 使用只读专用 rootfs、每例 4 MiB 私有 `/tmp`、UID/GID 65534、独立 PID 和网络命名空间，关闭回环接口和 procfs。内置 Kafel 白名单允许 Python 启动、fork、管道和 wait4 等调用，禁止 socket 和 kill。监督进程作为 PID 1 退出时由内核终止其余进程。宿主从组外读取计量。
- 由节点管理员提供可信工具链。nsjail、rootfs 标记、Python 可执行文件、tmp 挂载点和上级目录必须由 root 持有，组和其他用户不可写。使用规范绝对路径，rootfs 内禁止嵌套挂载。标记用于识别专用目录，工具链内容和动态库完整性由部署方保证。进程清空环境，动态依赖需通过系统库路径、静态链接或受保护的 RPATH 解析。

## 语言 rootfs 配置

以下变量和工具要求记录未来重新启用语言时需要准备的边界。Java、Rust、Go、Node.js、PyPy3 当前在配置层关闭，设置对应变量不会将它们加入 worker 的受支持语言集合。Python/GCC 变量要求指向 root 持有、组和其他用户不可写的规范绝对路径。多个已支持变量可指向同一个 rootfs，也可指向不同 rootfs。每个已启用 rootfs 都要有 /tmp 目录、/dev/null 挂载目标和对应内容为 v1 的根目录标记文件。

| 环境变量 | 必需工具路径 | 标记文件 |
| --- | --- | --- |
| CODENEXUS_NATIVE_ROOTFS | /usr/bin/python3、Python 标准库和 ctypes | .codenexus-python3 |
| CODENEXUS_NATIVE_GCC_ROOTFS | /usr/bin/gcc、/usr/bin/g++、C/C++ headers、libstdc++、libgcc 和运行时动态库 | .codenexus-gcc |
| CODENEXUS_NATIVE_JAVA_ROOTFS | /usr/bin/python3、/usr/bin/javac、/usr/bin/java、/usr/bin/jar、完整 JDK/JRE 模块和动态库 | .codenexus-java |
| CODENEXUS_NATIVE_RUST_ROOTFS | /usr/bin/python3、/usr/bin/rustc、Rust 标准库、链接器和 C 运行库 | .codenexus-rust |
| CODENEXUS_NATIVE_GO_ROOTFS | /usr/bin/python3、/usr/local/go/bin/go、Go 编译器和标准库。Go 工具链需接受生成的 go 1.19 module 声明 | .codenexus-go |
| CODENEXUS_NATIVE_NODE_ROOTFS | /usr/bin/python3、/usr/bin/node、Node.js 动态库 | .codenexus-nodejs |
| CODENEXUS_NATIVE_PYPY_ROOTFS | /usr/bin/python3、/usr/bin/pypy3、PyPy 标准库和动态库 | .codenexus-pypy3 |

编译器及其辅助进程、解释器和用户产物都在 nsjail/cgroup 中运行。标准 I/O 是唯一支持的模式。rootfs 不应含嵌套挂载。动态依赖必须能从 jail 内的系统库路径或受保护的 RPATH 解析。工具链内容和版本由节点管理员固定，部署后运行 codenexus-worker --check-sandbox。只有通过该探测、runner 测试和 PostgreSQL Worker/Samples 复验的语言才可在配置层启用。

## 临时节点

复验环境为 Colima Ubuntu 24.04 aarch64、Linux 6.8、Debian bookworm Python 3.11 与 GCC、nsjail `d86985b`、Kafel `df38168`。x86_64 路径尚待实机验证。以下命令在一次性 Linux arm64 节点的仓库根目录执行，使用 Bash、Docker、systemd、sudo 和支持本工作区的 Rust 工具链。Docker 用于构建工具链，判题由 VM 中的 nsjail 直接执行。工具链 rootfs 要同时包含受保护的 Python 解释器/标准库和 GCC/G++ 及其动态库。

先创建专用工具链目录。下例仅复制复验需要的解释器、标准库和动态依赖，其他 Python 扩展可能需要补充动态库。

```bash
set -euo pipefail
node=$(sudo mktemp -d /opt/cn-native.XXXXXXXX)
sudo chmod 755 "$node"
docker run --rm -i rust:bookworm bash -se <<'BUILD' | sudo tar -xf - -C "$node"
set -o pipefail
exec 3>&1 1>&2
apt-get update -qq
apt-get install -qy flex bison libprotobuf-dev protobuf-compiler python3 patchelf
mkdir /build /fixture
cd /build
curl --retry 3 --retry-all-errors -fsSL https://codeload.github.com/google/nsjail/tar.gz/d86985bdfbf28669d56418ca09d99d994df70885 -o /tmp/nsjail.tgz
curl --retry 3 --retry-all-errors -fsSL https://codeload.github.com/google/kafel/tar.gz/df38168919485d6dbc51cf69f440f08ef72d7fc8 -o /tmp/kafel.tgz
tar xzf /tmp/nsjail.tgz --strip-components=1
tar xzf /tmp/kafel.tgz --strip-components=1 -C kafel
make -j2
cd /fixture
cp /build/nsjail .
cp -L /lib/aarch64-linux-gnu/libprotobuf.so.32 .
patchelf --set-rpath '$ORIGIN' nsjail
mkdir -p root/{usr/bin,usr/lib,tmp,lib/aarch64-linux-gnu}
cp -L /usr/bin/python3 root/usr/bin/
cp -r /usr/lib/python3.11 root/usr/lib/
cp -L /lib/ld-linux-aarch64.so.1 root/lib/
cp -L /lib/aarch64-linux-gnu/{libm.so.6,libc.so.6,libexpat.so.1,libz.so.1,libffi.so.8} root/lib/aarch64-linux-gnu/
echo v1 >root/.codenexus-python3
tar -cf - . >&3
BUILD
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

## 2026-12-29 双限标定

在上述 4 vCPU 节点运行 `native_calibration`，固定题目时限 125 ms、墙钟保护 875 ms、内存 64 MiB。每批一次提交 100 个用例，依次使用 1 个和 8 个执行线程。两组使用相同的 Python 参考程序，以 `time.process_time_ns()` 控制忙循环目标，输入 100 ms（0.8×）或 150 ms（1.2×），预期输出 `ok`。每次均经过独立 nsjail 和 cgroup。

| 并发 | 目标 CPU | 通过 | TLE | 本地排队 p95 (ms) | 整组 CPU p95 (µs) | 选手墙钟 p95 (ms) | 吞吐 (例/s) |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 100 ms | 100 | 0 | 12920 | 123915 | 102 | 7.27 |
| 1 | 150 ms | 0 | 100 | 15914 | 165489 | 134 | 5.87 |
| 8 | 100 ms | 100 | 0 | 3409 | 178625 | 294 | 26.34 |
| 8 | 150 ms | 0 | 100 | 3995 | 176251 | 340 | 22.48 |

两个负载下参考解 TLE 率和超限解误通过率均为 0/100。完整测试耗时 39.08 秒，结束后委派目录残留用例组为 0。本地排队时间从整批提交计至执行线程领取该例，p95 取排序后的第 95 个值。吞吐为 100 除以该批总秒数。该测试直接调用原生运行器，排队数据只覆盖本地测试队列。8 并发参考解的整组 CPU p95 达到 178625 µs，判限使用 fork 前基线之后的增量。

定向测试 `native_dual_limits` 验证了睡眠 200 ms 通过、睡眠 2 秒触发墙钟保护、150 ms 忙循环和仅由孙进程消耗 CPU 时均在墙钟截止前触发 TLE，并检查选手进程没有继承计量描述符。Docker 的 `python_batch_measures_wall_inside_container` 回归测试在设置 500 ms 时测得超时墙钟 500 ms。

PostgreSQL 判题流程使用主仓 `--locked` 构建，设置 CPU 预算 250 ms、墙钟保护 1250 ms。忙循环 TLE、短睡眠通过、长睡眠 TLE，对应的选手墙钟分别为 249、600、1250 ms。
