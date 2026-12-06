# Web 网关已登录查分容量

部署配置及连接预算见[部署容量与连接预算](deployment-capacity.md)。当前网关的排队行为与容量实测见[网关同步查分复测](poll-review.md)。

## 测量路径

Go 客户端使用 HTTP/1.1 长连接，每条连接持有一个已预置的真实有效会话和一份本人提交。网关组只发送 `__Host-codenexus_session` Cookie。请求经过 `codenexus-web` 的来源限流和 Cookie 转换，再经独立 HTTP 连接到 `codenexus-status`。后者到 PostgreSQL 验证活动会话和提交所有者，读取提交状态。每个成功响应核对提交号、题号、版本、状态、判定和分数。300 与 30,000 个连接两档均单独验证其他账户的提交返回 404、查不到会话的规范格式 token 返回 401。

测试使用本机 release 二进制、Apple M5 Pro（18 个逻辑 CPU）和 Docker PostgreSQL 16.16（4 CPU）。每轮创建独立数据库。在同一个查分进程上启用 8 个回环监听，所有监听共用 4 个数据库 worker、批长上限 256、队列 40,000。网关组启动 8 个进程，每进程绑定独立回环端口并与一个查分监听配对，客户端轮转分配，30,000 连接时每网关 3,750 条。长连接客户端来自同一回环 IP `127.0.0.1`，大档显式分配约 30,000 个源端口以避开 macOS 16,384 个自动端口的范围。本机及各进程必须能打开足够的文件描述符。各网关保留每来源每秒 24,000 次、突发 32,000 次的默认查分限额，无可信代理配置。早期配置将每网关在途查分代理请求上限从 2,048 调为 4,096。当前每网关的 4,096 个请求预算同时包含转发中和等候的请求。

每档先建连并成功读取一次再计时。同步轮次统一放行，每客户端请求一次。连续轮次由 300 个客户端各查 100 次，收到响应即发下一次。错峰轮次由 30,000 个客户端各每 2.5 秒查一次，首请求均布于首个周期，60 秒内每客户端共查 24 次。延迟从单次发请求至验证响应完成，吞吐按所有请求的计时区间计算。

本试验覆盖已经登录的 Cookie 查分，不含登录密码校验、浏览器渲染、明文回环以外的网络、TLS、生产部署、实际判题和混合负载。预置提交的状态固定，判题吞吐与写入容量沿用各自的测量。[直连 HTTP 查分](status-http-benchmark.md) [混合负载](mixed-load.md)

## 复跑

需要 Go 1.25 或更新版本、Rust、Docker 和本地 PostgreSQL 镜像。各命令创建并回收独立实例。顺序执行以降低相互干扰。

```sh
cargo build --locked --release --bins
python3 scripts/bench_status_http.py --rounds 0 --sustained-reads 100
python3 scripts/bench_status_http.py --rounds 0 --sustained-reads 100 --web
python3 scripts/bench_status_http.py --connections 300 30000 --rounds 1 --sustained-reads 0 --poll-rounds 0 --web
```

输出为 JSON Lines，分别记录预热、权限探针、同步、连续及错峰轮询。请求校验失败时命令返回非零退出码。任一客户端单次请求失败后，该连接当轮剩余计划请求也计为失败，因此错误列由实际失败和未完成的计划请求组成。
