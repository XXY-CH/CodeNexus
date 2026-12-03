# V2 比赛与判题性能 · 2026-12-03

## 判题吞吐

基线为 `b817095`。为了只测 Worker 的变化，候选构建在同一基线上叠加本次 Worker 和 runner 改动；两者均为 release 构建。Docker 4 CPU，PostgreSQL 16，Python 镜像摘要 `sha256:c5ba3deef00c7758561a0f03c26f44f10589263d40e732b8748e0d1f38f6dd89`。

每批预装 32 份混合提交，每题 4 个用例；用例失败时提前结束。计时从启动 Worker 到队列排空并退出，覆盖容器执行和结果写回。每组按交错顺序各跑三轮。18 批共 576 份提交逐条验证判定、领取次数为一、终态无租约。

| 同时判题数 | 旧版中位耗时 | 新版中位耗时 | 吞吐提升 |
|---:|---:|---:|---:|
| 4 | 4.388 s | 3.764 s | 16.6% |
| 16 | 3.192 s | 2.851 s | 12.0% |
| 32（两进程各 16） | 3.044 s | 2.722 s | 11.8% |

独立容量检查使用整合比赛功能的 release Worker，单进程 64 路、64 份提交、每题 2 个用例，用时 3.829 s，全部判定正确且只领取一次。该批用例数和上表不同，不能作为倍速对照。基线单路跟踪中，每个用例的 Docker create、start（含执行）、rm 三段中位数分别为 27.7、99.8、11.8 ms。当前每个用例仍使用新建的独立容器。

复现示例，分别准备旧版和候选 Worker 的 release 二进制，两种镜像均须已在本地：
```sh
python3 scripts/bench_worker.py --baseline /path/to/old-worker --candidate /path/to/new-worker \
  --python-image public.ecr.aws/docker/library/python:3.12-alpine --postgres-image pgvector/pgvector:pg16
```

## 已授权的积分榜查询

在 M5 Pro 上通过本地 Docker PostgreSQL 16，使用 release 构建、同一连接、1,000 名选手、6 道题、24,000 次已判提交。基线每次鉴权并运行相同排名 SQL，采样 100 次；热读每次仍向数据库鉴权、检查版本，再返回 1,000 行结果，采样 1,000 次。测量边界为内核函数返回，不含 HTTP 序列化或浏览器渲染。

| 指标 | 每次计算 | 命中缓存 | 加速 |
|---|---:|---:|---:|
| p50 | 26.187 ms | 0.271 ms | 96.6× |
| p95 | 26.654 ms | 0.330 ms | 80.8× |

每个 Store 仅保留一份全榜、一份冻结榜。新报名或正式提交的判定变化会在同一写事务中更新比赛版本。权限、比赛、冻结截止和版本均匹配时才复用；高频写入、频繁切换比赛和新连接会增加重算。该数字仅适用于榜单未变化的读取。复现需要单独的空测试库，设置 CODENEXUS_TEST_DATABASE_URL，再运行：
```sh
CODENEXUS_BENCH_SCOREBOARD=1 cargo test --release --locked --lib scoreboard_postgres -- --ignored --nocapture
```
