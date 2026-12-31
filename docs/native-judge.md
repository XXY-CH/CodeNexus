# Linux 原生判题节点

Worker 和 Samples 默认使用 nsjail、cgroups v2 和 seccomp-bpf。完整工具链支持 Python 3、C11、C++17、C++20、Java 21、Rust、Go、Node.js 和 PyPy 3。标准输入输出、文件 I/O、独立 Checker、Interactor、公开样例、自测和 Hack 均由原生路径处理。提交答案直接比对，配置 Checker 时另开沙箱。缺少工具、委派或计量时报告基础设施错误。

## 装配和探测

使用支持用户命名空间和 cgroups v2 的专用 Linux x86_64 或 arm64 主机或虚拟机。macOS 上使用 Linux VM。Compose 由 Docker 构建和启动服务，Worker 和 Samples 直接启动 nsjail。两者各有私有 cgroup 命名空间，启动时需要 `SYS_ADMIN` 等权限重挂该命名空间的 cgroup 并创建子组。外层两个服务设置 `apparmor:unconfined` 和 `seccomp:unconfined`，内层每个 jail 加载按阶段区分的 seccomp 策略。Compose 的完整启动流程见[部署说明](v2.0.0-refactor.md)。

**安全边界在专用 Linux 主机或虚拟机。** 外层 Worker 和 Samples 有挂载等高权限。内层沙箱一旦失守，攻击者可能触及判题服务的环境、网络和同机资源。单教师部署也应使用专用 VM，避免与个人工作目录、其他站点或高价值服务共用主机。

源码 Compose 部署先执行 `python3 scripts/prepare_compose.py --check`，核对当前 Docker 上下文的 Linux Engine API ≥ 1.41（20.10+）、Compose ≥ 2.15 和 cgroups v2。实际启动时，入口还会检查进程为 PID 1、cgroup 路径为 `0::/`，确认内核提供 CPU、进程数、内存与交换限制，以及 `memory.peak` 和 `cgroup.kill`。旧机房主机可迁入满足要求的 Linux VM。Docker 版本较旧但内核满足要求时，也可采用下方 systemd 委派方案。保留 `cgroup: private`，重挂操作必须限制在私有命名空间内。

独立节点可在同架构构建机使用 Docker 导出工具链，再将归档安装到判题节点。判题时只需要工具链、Linux 和数据库连接。每次升级使用新的空目录，随二进制一起替换并重启服务。目录、上级路径和工具文件须归 root 所有，组和其他用户不可写。使用规范绝对路径，rootfs 下禁止嵌套挂载。

~~~sh
bash scripts/setup_native_node.sh --output-tar /tmp/cn-native.tar.gz
sudo mkdir -p /opt/cn-native
sudo tar -xzf /tmp/cn-native.tar.gz -C /opt/cn-native --numeric-owner
sudo chmod -R go-w /opt/cn-native
~~~

在构建机本地直接安装可用 `bash scripts/setup_native_node.sh --install-dir /opt/cn-native`。装配脚本使用 nsjail `d86985b`、Kafel `df38168`、Rust 1.90 构建的监督器和 Debian trixie 工具链。包的修订版本随构建源变化，比赛期间应在所有节点复用同一归档。

以下命令在源码目录运行。使用发布包时将 `target/release` 换成 `bin` 并跳过 Cargo 构建。长期运行的服务也需配置 `Delegate=yes`，在独立叶子组启动进程，并为父组下的判题任务委派 cpu、memory 和 pids。分别向 Worker、Samples 注入各自的最小权限数据库连接和服务配置。

~~~bash
cargo build --workspace --locked --release --bins
sudo systemd-run --quiet --pipe --wait --collect -p Delegate=yes \
  --working-directory="$PWD" /bin/bash -se <<'CHECK'
export CODENEXUS_JUDGE_BACKEND=nsjail
export CODENEXUS_NSJAIL=/opt/cn-native/nsjail
export CODENEXUS_NATIVE_ROOTFS=/opt/cn-native/root
export CODENEXUS_NATIVE_GCC_ROOTFS=$CODENEXUS_NATIVE_ROOTFS
export CODENEXUS_NATIVE_FULL_ROOTFS=$CODENEXUS_NATIVE_ROOTFS
export CODENEXUS_CGROUP_ROOT=/sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)
mkdir "$CODENEXUS_CGROUP_ROOT/worker"
echo $$ > "$CODENEXUS_CGROUP_ROOT/worker/cgroup.procs"
echo '+cpu +memory +pids' > "$CODENEXUS_CGROUP_ROOT/cgroup.subtree_control"
./target/release/codenexus-worker --check-sandbox
if compgen -G "$CODENEXUS_CGROUP_ROOT/cnx-*"; then exit 1; fi
CHECK
~~~

`CODENEXUS_NATIVE_ROOTFS` 提供 Python 和 Rust 监督器，`CODENEXUS_NATIVE_GCC_ROOTFS` 增加 C/C++，`CODENEXUS_NATIVE_FULL_ROOTFS` 在前两者之上增加其余五种语言。调度按节点工具链领取，只有完整原生节点领取 Hack。部署时用 `--check-languages` 核对数据库启用语言和执行探针。原生节点升级须同步更新 rootfs 中的 `/usr/bin/cn-supervisor`。

## 资源与性能

- 编译器、选手、Checker 和 Interactor 分别进入独立 jail，使用只读根目录、UID/GID 65534、独立 PID 和网络命名空间，禁用 procfs 与回环。每次执行有独立的 64 MiB 临时文件系统，编译为 192 MiB。单文件上限为 32 MiB。
- Worker 和 Samples 各自维护进程内编译缓存。键包含语言、工具链根目录和源码，最多 128 项、128 MiB，只收录成功的编译产物。并发冷启动可能各自编译一次。部署替换工具链后必须重启进程。产物封存在只读 memfd 中，ELF 通过描述符执行。JVM 需要路径，监督器按偏移读取共享 JAR 并在每例私有 tmpfs 内建立只读副本。
- `CODENEXUS_WORKER_CONCURRENCY` 控制并发提交数，`CODENEXUS_CASE_CONCURRENCY` 控制同组内每批测试点数，默认 2，允许 1–8。进程最多同时调度 64 个测试点。每批按原顺序归并，首个失败之后的同组结果按跳过处理，后继组遵循依赖。设为 1 可逐例运行。每个并行测试点都有独立的内存预算和输入输出缓冲。
- 迁移 11 为普通任务、编译语言任务和 Hack 安装通知触发器。常驻 Worker 先 LISTEN，再尝试领取，事务提交后由空载荷 NOTIFY 唤醒。每秒兜底扫描过期租约，领取和写回始终校验数据库状态。`--once` 与 `--drain` 完成当前工作后退出。
- Rust 监督器在启动选手前读取 `cpu.stat` 的 `usage_usec`，用整组增量判 CPU 超限，包含解释器启动、后代和监督开销。单组平均 CPU 带宽上限为一核。普通和 SPJ 的墙钟保护为 `3 × 该语言实际时限 + 500 ms`，从同一启动边界计量。交互器另行计算对话等待预算。`judged_cpu_time_us` 是监督器用于判限的最后一次 CPU 增量，`cpu_time_us` 为清空后的整个选手组总量，含 nsjail 启动和清理。`learner_wall_ms` 包含等待和观察退出的调度误差。
- `memory.max` 限制整组，禁用 swap。Java 的最低内存预算是 96 MiB，Node.js 和 PyPy 是 64 MiB。`memory.events` 判断 OOM，`memory.peak` 提供峰值。退出时通过 `cgroup.kill` 清空进程并删除子组。编译、独立 Checker 和 Interactor 各有独立的计量边界。

## 九语言时限标定

核心迁移 12 为草稿和题目版本增加 `limits.time_policy`。原有版本、旧草稿和省略该参数的 API 请求沿用 `uniform`。教师在网页新建题目时默认选择 `language_v1`，也可选统一时限。采用新规则需发布新版本。正式提交、重判、文件 I/O、交互、样例和自测使用相同策略。Hack 分别按参考解和目标程序语言计算。仅提交答案、编译器、Checker 有各自的处理逻辑。

`language_v1` 的每例 CPU 预算为 `min(10000, ceil(基础毫秒 × 倍率) + 启动补偿毫秒)`。10 秒上限沿用已有租约、样例请求和墙钟预算，基础时限较长时倍率会受限。题目详情返回 `language_time_ms`，IDE 随所选语言显示有效预算。每个节点应部署相同的 Worker、Samples 和工具链版本。

Linux arm64，Colima 4 vCPU、6 GiB，九语言 nsjail，串行执行。按 `judged_cpu_time_us` 取每项 11 次运行的中位数。表内计时列单位为毫秒。启动项含解析一个整数和输出，递推项迭代 400 万次，排序项生成并排序 20 万个整数。三项均核对输出，编译耗时单独计量。

| 语言 | 启动 | 递推 | 排序 | 倍率 | 补偿 ms | 基础 1 s 时的预算 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| C++17 | 0.573 | 15.186 | 8.624 | 1 | 0 | 1000 |
| C++20 | 0.464 | 15.036 | 8.595 | 1 | 0 | 1000 |
| C11 | 0.531 | 15.004 | 12.012 | 1 | 0 | 1000 |
| Rust | 0.588 | 14.160 | 2.851 | 1 | 0 | 1000 |
| Go | 0.719 | 15.767 | 11.563 | 1 | 0 | 1000 |
| Java 21 | 14.682 | 32.725 | 70.079 | 3 | 15 | 3015 |
| Node.js | 39.449 | 57.341 | 49.876 | 1.5 | 40 | 1540 |
| PyPy 3 | 9.831 | 90.763 | 32.972 | 4 | 10 | 4010 |
| Python 3 | 5.289 | 177.896 | 36.531 | 7 | 5 | 7005 |

每种语言先减去自身启动时间，再将两个负载分别除以 C++17 同项耗时，取几何平均，按 0.5 就近取整并限制在 1–8 倍。启动补偿取本语言启动时间减去放大后的 C++17 启动时间，差值低于 1 ms 时取 0，其余向上取整到 5 ms。

同一台虚拟机三轮测得 Python 倍率分别为 6.5、7、6.5，Node.js 为 1、1.5、1，其他语言倍率一致。表中采用第二轮的测量值，给两个临界语言留出余量。实际表现受架构、标准库、JIT 和题型影响，正式比赛应在赛机用代表性题解复核。

在 v2.0.2 源码目录中，先对全新测试栈执行 `python3 scripts/verify_compose.py`，随后运行 `python3 scripts/calibrate_languages.py --rounds 11`。脚本创建测试账号，通过本机 Samples API 执行 297 次自测并输出 CSV。更换硬件后的测量只输出建议，改变已发布策略需要新策略名称与新题目版本。

## 复验

在上面的委派环境内，向专用回环 PostgreSQL 16 提供 `PGUSER`、`PGPASSWORD`、`PGPORT` 和 `psql`。账号需要创建临时库的权限。运行 `python3 scripts/verify_native.py --bin-dir target/release` 验证九语言正式任务、编译诊断、计量、超时和 Samples。发布包使用 `--bin-dir bin`。测试结束后自动删除临时库。

在源码构建机预先用 `cargo test --release --locked -p codenexus-core --lib --no-run` 生成测试程序，在相同委派环境运行该程序并传 `--ignored --test-threads=1 --nocapture native_ --skip native_gcc_timeout`。单独为 `native_gcc_timeout` 设置 `CODENEXUS_COMPILE_TIMEOUT_SECS=1`。Docker 对照仅供回归测试，需要同时指定 Cargo feature `docker-reference` 和 `CODENEXUS_JUDGE_BACKEND=docker`。

### 2026-12-31 校准

Colima Linux arm64，4 vCPU，Python 参考解，CPU 时限 125 ms。每组一次性释放 100 个测试点。排队从释放到本地调度，吞吐含准备和清理。测试结束后未发现遗留的 `cnx-*` 子组。

| 并发 | 目标 CPU | AC / TLE | 排队 p95 | 墙钟 p95 | 例/秒 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 100 ms | 100 / 0 | 11243 ms | 109 ms | 8.37 |
| 1 | 150 ms | 0 / 100 | 13293 ms | 131 ms | 7.06 |
| 8 | 100 ms | 100 / 0 | 2433 ms | 314 ms | 35.83 |
| 8 | 150 ms | 0 / 100 | 3015 ms | 381 ms | 29.64 |

其他架构、语言和长题需各自标定。课堂与比赛结果见[混合负载](mixed-load.md)。
