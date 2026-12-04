# 公开刷题验收与非判题性能

2026-12-04，本地 PostgreSQL 16.16、4 vCPU Docker、release 构建。功能验收用真实 Python Worker 出分。性能验收终点分别取 HTTP 响应、内核调用返回或事务提交，计时阶段关闭 Worker。

## 学生刷题

在受信任的配置端，用 `Store::create_account` 建号，调用 `Store::publish` 固定测试数据，再用 `Store::publish_public_problem` 指定公开版本、题面、难度、标签和样例。旧库激活的判题版本也须显式选择公开题面。公开样例由发布者单独提供，数据库中的判题用例仅供 Worker 使用。

| HTTP 接口 | 客户端行为 |
|---|---|
| `POST /v2/sessions` | 发送 JSON 字段 `id`、`password`，用返回的 `token` 设置后续请求的 Bearer 头。 |
| `GET /v2/problems` | `id`、`tag`、`difficulty`、`solved=true/false` 可组合，`limit` 为 1–100。把 `next` 的值 URL 编码后传给 `after` 取下一页。 |
| `GET /v2/problems/{id}` | 取得题面、当前版本、公开样例和难度颜色。 |
| `POST /v2/practice/submissions` | 发送 `problem_id`、题面返回的 `revision`、`language`（`python3` 或 `cpp`）、`source`、`request_id`。收到 202 表示提交和任务已经持久化。一次提交的重试复用同一 `request_id`，改码重新提交使用新值。相同键对应不同内容返回 409，未公开版本返回 404。 |
| `GET /v2/submissions/{id}/status` | 查看本人提交的状态与分数。 |
| `GET /v2/me/submissions` | 本人各场景的提交按接收时间倒序，同秒按提交 ID 倒序。传入 `limit` 和上一页 `next` 对应的 `before` 游标可继续翻页。 |
| `GET /v2/me/profile` | 返回公开练习去重通过数、等级、颜色和距下一级的题数。 |

`tests/practice_http.rs` 从登录开始，核对首次公开前不可提交、按题号查找、样例内容、两个请求并发重试只写入一次、改码重用键返回冲突、排队、真实 Python AC、个人已解题筛选和历史记录。`scripts/verify_personal_http.py` 另检查撤销会话、跨用户游标、同秒翻页、运行中与排队中记录。验收使用本机 HTTP 客户端。浏览器内编辑、样例实际试跑及编译诊断仍在首发清单内。

本轮分组执行了 Cargo 的全部 50 个测试项，35 个由默认命令执行，15 个需要数据库、容器或专用负载。全部通过，包含一个子进程测试辅助项。另用规划分支的原 DDL 和合成数据复验了改造版 UOJ 的迁移、对账和激活，真实生产快照仍待验证。50/50 是现有测试项的执行结果，需求覆盖范围见[场景清单](oj-scenario-audit.md)。

## 300 并发与 100 倍目标

| 对照项 | 基线 | 候选 | 加速 |
|---|---:|---:|---:|
| 300 人查分，内核 p95 | 147.87 ms | 2.25 ms | 65.6× |
| 300 份公开练习入队，整批事务确认 | 127.19 ms | 8.19 ms | 15.5× |
| 300 人读取同一份热榜，整批返回 | 67.80 ms | 0.643 ms | 105.4× |
| 300 个独立 HTTP 交题，确认 p95 | 173.34 ms | 76.32 ms | 2.27× |

查分用两条数据库连接，三个交错轮次取中位数，身份和归属均逐条核验。内核入队沿用既有对照，四连接逐笔提交对一个预组批次，事务提交后另行核对 300 条记录和任务。HTTP 写入另测独立请求，四条数据库连接，基线和候选各跑三轮，分别取中位数。合并提交及任务写入后，三轮 HTTP p99 为 87.15、80.01、81.21 ms，900 个响应均成功。该对照按先基线后候选的次序执行。

热榜有 1,000 名选手、24,000 条已判记录。300 名已认证观众的调用同时备好，基线在一条数据库连接上逐个读取热缓存，候选在同一连接上批量核验参赛身份和榜单版本，按权限共享冻结榜或全榜。交错执行五轮取整批耗时中位数，验证每个返回的 1,000 行。此项仅覆盖内核热读，组批等待、HTTP 传输和浏览器绘制另需计时。原有重算榜单对单次热读取的 p50、p95 加速分别为 103.9×、85.1×。

本机 30,000 个预热 HTTP 长连接每 2.5 秒错峰查分，60 秒完成 720,000 次，零错误，p95 为 2.02 ms，p99 为 7.02 ms。三轮 30,000 人同步查分的 p99 为 410.58、594.90、497.25 ms。容量结论覆盖已登录者查询本人状态。

## 复跑

使用本机 Docker、Rust、Python。3 万连接另需 Go 及充足的文件描述符。脚本创建临时数据库并在结束时清理。

```sh
cargo build --release --locked --bins
python3 scripts/verify_personal_http.py
python3 scripts/bench_practice_http.py
python3 scripts/bench_nonjudge.py
python3 scripts/bench_status_http.py --connections 300 30000 --rounds 3 --sustained-reads 100 --poll-rounds 24
```

`bench_nonjudge.py` 按原有基线检查内核查分、批量入队、单次热榜和新增的 300 人热榜，任一已测加速项低于 100 倍即返回非零。本轮门槛未通过。独立 HTTP 写入和 3 万 HTTP 连接使用各自脚本验收。全站仍缺课堂、赛事等入口的独立 HTTP 延迟对照。
