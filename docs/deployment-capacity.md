# 部署容量与连接预算

先按目标负载估算 HTTP 请求数和套接字，再按各进程的 worker 数给 PostgreSQL 留连接。增加监听地址只分散连接入口，同一个 `codenexus-status` 进程的连接上限、队列和数据库 worker 由所有监听共享。

## 单教师和集群规模

单教师 Compose 常驻五个服务，一个业务库。启用 `--with-redis` 后加一个共享缓存。`--cluster` 使用四个业务库、十一个常驻服务，需额外计算社区、学习、教学和 Events 的连接池及投影同步负载。四个逻辑库共用同一 PostgreSQL 实例时，共享连接总额。[部署说明](v2.0.0-refactor.md)

原生判题每路提交默认同时运行最多两个同组测试点。单进程并发测试点上限为 `worker 数 × min(每批点数, floor(64 / worker 数))`。Compose 默认两路提交，最多同时运行四个测试点。估算内存时还需计入独立编译器、Checker、Interactor 和 Samples。按语言调整时，Python 的 1000 ms 基础时限对应 7005 ms CPU 预算，普通题墙钟保护达到 21515 ms。使用赛机实测各语言长题的排队与出分分位数。[原生资源预算](native-judge.md)

## PostgreSQL 连接

每个 worker 或样例数据库槽最多保留一条 PostgreSQL 会话。使用直连 PostgreSQL 时，按每个实例上同时运行的进程逐一相加。

| 进程 | 每进程连接预算 | 排队与批处理默认值 |
|---|---|---|
| `codenexus-status` 查分 | `CODENEXUS_POLL_WORKERS`，默认 4，范围 1–32 | `CODENEXUS_POLL_QUEUE` 默认 40,000、上限 65,536。`CODENEXUS_POLL_BATCH` 默认 256、上限 1,024，且不能大于队列。 |
| `codenexus-status` 练习、题库和个人查询 | `CODENEXUS_PRACTICE_WORKERS`，默认 4，范围 1–32 | `CODENEXUS_PRACTICE_QUEUE` 默认 512、上限 4,096。练习提交最多 64 份一批。 |
| `codenexus-status` 注册和登录 | `CODENEXUS_AUTH_WORKERS`，默认 2，范围 1–32 | `CODENEXUS_AUTH_QUEUE` 默认 64、上限 4,096。`CODENEXUS_AUTH_UPLOADS` 默认 16，单独限制并发读认证请求体。 |
| `codenexus-web` 浏览器和业务接口 | `CODENEXUS_WEB_STORE_WORKERS`，默认 4，范围 1–32 | `CODENEXUS_WEB_STORE_QUEUE` 默认 64、上限 4,096。反代请求用上游对应服务的连接。 |
| `codenexus-samples` 样例服务 | `CODENEXUS_SAMPLES_DB_CONCURRENCY`，默认 4，范围 1–64 | `CODENEXUS_SAMPLES_CONCURRENCY` 默认 2，单独限制样例执行。 |
| `codenexus-worker` 正式判题 | `CODENEXUS_WORKER_CONCURRENCY`，独立进程默认 1，Compose 默认 2，范围 1–64 | 持续运行和 `--drain` 各路打开一条连接。`--once` 与 `--check-languages` 各用一条。 |

```text
应用连接峰值 = ∑(每个 status 的查分 + 练习 + 认证 worker)
             + ∑(每个 Web 的 Store worker)
             + ∑(每个样例服务的数据库槽)
             + ∑(每个正式判题进程的连接)
普通连接余量 = max_connections - superuser_reserved_connections - reserved_connections
             - 应用连接峰值 - 同时使用的其他普通连接
```

把其他应用、运维命令、监控、迁移以及滚动发布中并存的新旧进程计入峰值。比如 1 个默认 `status`、8 个默认 `web`、1 个默认样例服务及 1 个 16 路判题进程，应用峰值为 `10 + 32 + 4 + 16 = 62`。若 PostgreSQL 16 的 `max_connections=100`、`superuser_reserved_connections=3`、`reserved_connections=0`，另计 10 条普通运维连接后，余量为 25。若发布时再起一套 8 个 Web，就会多出 32 条，应分批替换或重新核算。

用有权限查看实例状态的连接执行以下 SQL。在服务的数据库连接配置中分别设置 `application_name`，可以按服务核对空闲与活跃会话。采样会计入执行查询的连接。

```sql
SHOW max_connections;
SHOW superuser_reserved_connections;
SHOW reserved_connections;

SELECT datname, application_name, state, count(*) AS sessions
FROM pg_stat_activity
WHERE backend_type = 'client backend'
GROUP BY datname, application_name, state
ORDER BY sessions DESC;
```

应用的 Store 会复用会话内的预备语句，交互池还会设置会话级超时。如果在应用与 PostgreSQL 间加连接池代理，分别核算应用到代理、代理到 PostgreSQL 两段，并验证代理保留这些会话行为。连接计数和保留槽定义见 [PostgreSQL 16 连接设置](https://www.postgresql.org/docs/16/runtime-config-connection.html)。

## HTTP 连接和轮询吞吐

| 层级 | 默认设置和计算口径 |
|---|---|
| HTTPS 入口 | 分别数客户端侧和到 Web 的套接字。按部署使用的 HTTP 版本、空闲回收和上游复用测峰值。 |
| `codenexus-web` 入站 | 由 HTTPS 入口限制到 Web 的连接并回收空闲连接。Web 进程的文件描述符上限应覆盖入站、出站和其他打开的文件。 |
| Web 到 `status` | `CODENEXUS_WEB_UPSTREAM` 指向本机回环地址。每个 Web 进程的 `CODENEXUS_WEB_POLL_UPSTREAM` 默认 4,096（包括等待和正在转发的查分请求）；其中最多 64 个请求同时转发，等待最长 2 秒。`CODENEXUS_WEB_OTHER_UPSTREAM` 默认 128。空闲连接按各转发池的连接上限单独预算。 |
| Web 到样例服务 | 启用样例反代时，`CODENEXUS_WEB_SAMPLES_UPSTREAM_LIMIT` 默认 32。单独计入这个池的在途请求和空闲连接。 |
| `codenexus-status` 入站 | `CODENEXUS_STATUS_CONNECTIONS` 默认 40,000，范围 1–100,000，包含所有监听上的活跃和空闲连接。用完时直接关闭新接入的连接。HTTP 请求头读取限时 60 秒。 |

1. **稳态。** 用「实际正在轮询的会话数 ÷ 平均轮询间隔」估算请求速率。30,000 个会话每 2.5 秒查询一次，约 12,000 次/秒。如果 8 个同容量网关均分，每个约 1,500 次/秒。稳态平均在途请求数可以按请求速率乘以实测平均耗时估算，容量还需覆盖突发。浏览器新提交会立即请求状态，随后从 350 ms 逐渐退避到最长 2,400 ms。同步交题后的首轮和早期轮询应单测。
2. **突发。** 30,000 个 HTTP/1.1 客户端同时请求一次，8 个 Web 均分后每个约有 3,750 个并发请求。仓库的 [Web 网关压测](web-capacity.md) 因此设每个 Web 的 `CODENEXUS_WEB_POLL_UPSTREAM=4096`，8 个合计 32,768 个查分受理槽，其中最多 512 个同时转发。以此规划实际部署时，还须给其他路由、空闲上游连接和直连探针留出 `status` 连接位，并按分流最重的实例核算。
3. **文件描述符。** 每进程把入站和出站套接字相加，再计监听、数据库连接和其他文件。接续上例，每个 Web 有 3,750 条入站连接，保守按在途上限加空闲上限计出站，启用样例时合计 `3,750 + 2 × (64 + 128 + 32) = 4,198` 个套接字。8 个 Web 到 `status` 以同样方式得到 `8 × 2 × (64 + 128) = 3,072` 条的保守预算，实际占用峰值需在预发测量。`status` 进程应在配置的入站上限外给监听、数据库连接和其他文件留出余量。部署时检查服务进程实际继承的文件描述符上限及宿主总额度。若同一源 IP 到单个上游地址和端口的大量连接集中建立或重连，也检查可用临时端口和 `TIME_WAIT`。

队列满或代理在途槽不足会返回 `503`。用错峰、同步和混合负载分别测 `429`、`503`、断连、延迟分位数、数据库连接数，以及判题队列最老任务的等待时间。

判题吞吐以代表性题目的完成数/秒实测。历史 Docker 对照的 [32 份 Python 提交基准](performance.md#判题吞吐)中，4 路和 16 路的中位完成时间分别为 3.764 秒和 2.851 秒，相当于每秒约 8.5 和 11.2 份。[混合负载验收](mixed-load.md)中，16 路更早完成出分，查分的 p99 从 8.90 ms 增至 14.16 ms，课堂交题确认的 p99 从 448 ms 增至 1,320 ms。

## PostgreSQL 超时

查分、练习、认证、Web Store 和样例数据库槽都使用 `Store::connect_for_reads`，每次套接字建连默认限时 5 秒，可用数据库连接参数 `connect_timeout` 覆盖。连接后应用执行 `SET statement_timeout = '5s'`，使 PostgreSQL 对单条 SQL（含锁等待）限时 5 秒。正式判题和 `codenexus-init` 使用 `Store::connect`，建连默认限时 10 秒，语句超时和事务内空闲超时均为 60 秒，锁等待上限 30 秒。读连接另设事务内空闲超时 30 秒、锁等待上限 10 秒。

查分、练习、认证和 Web Store 等待 worker 返回结果最多 30 秒，包含排队。HTTP 等待到期后，已开始的 SQL 继续执行，直到完成或达到 PostgreSQL 的超时。连续出现数据库语句超时时，按 `application_name` 查看 `pg_stat_activity` 的 `wait_event_type`、`wait_event` 和运行时长，再用有代表性的数据复核慢查询及锁争用。单条语句与锁等待超时的定义见 [PostgreSQL 16 客户端连接设置](https://www.postgresql.org/docs/16/runtime-config-client.html)。

## 共享出口、IPv6 和来源限流

限流按实际来源归桶。IPv4 以单地址归桶，IPv4 映射的 IPv6 地址并入同一 IPv4 桶；非回环 IPv6 固定按 `/64` 归桶，同子网的设备和隐私地址共享配额。学校或运营商的 IPv4 NAT 也会把多个用户放进同一桶。

| 请求 | 网关默认的每来源持续速率 / 突发 | `status` 默认的每来源持续速率 / 突发 |
|---|---:|---:|
| 注册与登录 | 4 次/秒 / 16 次，`CODENEXUS_WEB_AUTH_RATE`、`CODENEXUS_WEB_AUTH_BURST` | 16 次/秒 / 64 次，`CODENEXUS_AUTH_RATE`、`CODENEXUS_AUTH_BURST` |
| 查分 | 24,000 次/秒 / 32,000 次，`CODENEXUS_WEB_POLL_RATE`、`CODENEXUS_WEB_POLL_BURST` | 受查分队列和连接上限限制 |
| 其他 | 128 次/秒 / 256 次，`CODENEXUS_WEB_OTHER_RATE`、`CODENEXUS_WEB_OTHER_BURST` | 受对应业务池容量限制 |

一个可信 HTTPS 入口后面，按 [API 的来源信任规则](backend-api.md#错误处理)配置 `CODENEXUS_WEB_TRUSTED_PROXY` 和 `x-codenexus-client-ip`，在 Web 与 `status` 使用同一个 `CODENEXUS_INTERNAL_AUTH_TOKEN`。`status` 在启用内部凭证后，认证路由使用由网关验证的客户端 IP。独立运行且未配置凭证的 `status` 按 TCP 对端归桶，经同一回环网关转发的登录会共享一个底层配额。

共享出口的估算按「一个来源在同一个限流进程上的请求」计算。比如有 300 名学生从同一出口在 30 秒内登录，平均 10 次/秒，均匀到达也会超过单网关的默认认证速率；如果同时发送，默认突发也会用完。单校部署可按实测的登录窗口和集中程度调认证速率与突发，同时核对认证 worker、上传槽、队列和正常认证耗时。公网多来源部署以每个进程观察到的来源数和突发为准，收到速率限制时检查 `429` 和 `Retry-After`；来源表填满时，新来源会收到 `503`，可检查 `CODENEXUS_WEB_RATE_PEERS` 与 `CODENEXUS_AUTH_PEERS` 的默认 16,384 桶是否适合来源规模。
