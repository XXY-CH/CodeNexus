# 判题事件与 Learning 投影

## 单库与四库

单教师默认在同库读取本地投影，Web 进程内提供学习功能。没有常驻 Events 时，判题事务仍写入 `codenexus_v2_outbox`。积压计数表示待投递条数，排查学生成绩时还要核对提交状态与学习投影。单库 `--with-redis` 只为 Web 开启共享缓存。

四库模式由 `codenexus-events` 将判题、通知和核心数据变更从本地 outbox 中继到 Redis Streams，并读取社区和教学回流。各域消费者按事件 ID 幂等写入本地投影。Redis 故障期间先保存事务记录，恢复后核对投递进度和各组 pending。`--status` 在数据库摘要后附加 `redis_streams=`，其中列出流长度、指定消费组的 pending 或 `unavailable`。流长度包含历史消息。[部署模式](v2.0.0-refactor.md#选用-redis-或四库集群)

## 单库本地投递

下列命令在共享数据库上运行。为本地投递进程移除 `CODENEXUS_REDIS_URL`，使用具有 outbox 及 Learning 投影权限的账号。`codenexus-events` 优先读取 `CODENEXUS_EVENTS_DATABASE_URL`，未设置时回退到 `CODENEXUS_DATABASE_URL`。升级时先运行 `codenexus-init`，确认写入进程已支持完成和撤销事件，再执行历史回填。

```sh
codenexus-init
codenexus-events --backfill --drain
codenexus-events
```

- 本地投递默认持续轮询，空闲时等待 500 ms。SIGINT 或 SIGTERM 会唤醒等待，正在处理的批次结束后退出。数据库错误会以非零状态退出，重启后可继续领取未确认事件。
- `--once` 最多领取一批。`--drain` 领取到没有可锁定事件为止，其他进程占用的行会被跳过。`--batch-size N` 默认 256，范围 1 到 65535。
- 单独运行 `--backfill` 按提交 ID 分页，将两类任务中当前已完成的判决写入 outbox 后退出。可追加 `--once` 或 `--drain` 投递。回填使用实际判题版本与任务分数，按事件类型、提交 ID 和 attempt 去重。中断后可从头重跑，已有确认时间保留。
- 单库 `--status` 输出为 `pending=<整数> oldest_pending_age_seconds=<整数|none> latest_published_at_unix_seconds=<整数|none>`。时间是 Unix 秒，零积压时最老年龄为 `none`，从未确认时最近确认时间为 `none`。状态来自单条 PostgreSQL 快照查询，可用于运维轮询和告警采集。
- `--prune` 输出固定为 `pruned=<删除数> retention_days=<天数> batch_limit=<上限>`。它清除已确认超过保留期的判题事件，默认保留 30 天。`--retention-days N` 可设为 1 到 36500 天，`--batch-size N` 同时限制单次删除数量。清理查询只选择 `published_at IS NOT NULL` 的行并使用 `FOR UPDATE SKIP LOCKED`，因此未消费记录不会被删，正在投递的记录会被跳过。重复执行可逐批清理。

```text
$ codenexus-events --status
pending=0 oldest_pending_age_seconds=none latest_published_at_unix_seconds=1798588800
$ codenexus-events --prune --retention-days 30 --batch-size 256
pruned=12 retention_days=30 batch_limit=256
```

## 单库一致性

判题完成和重判清除结果时，生产者在任务事务内分别写入 `submission.judged.v1` 和 `submission.judgment_revoked.v1`。`Store::deliver_judge_events` 按 outbox ID 使用 `FOR UPDATE SKIP LOCKED` 领取。每批在同一个 PostgreSQL 事务中更新 `public.codenexus_v2_learning_judgments` 并逐行写入 `published_at`。确认仅表示本库 Learning 消费完成。失败时整批回滚，已确认行保留。多个 worker 可并发领取不同记录，投影按 attempt 与撤销优先级保持幂等。

投影以 `submission_id` 为主键，按 `(attempt, revoked)` 取最大值。相同 attempt 的撤销优先，清空 `verdict` 和 `score_basis_points`，并保留撤销记录以阻止旧事件恢复判决。更高 attempt 可覆盖撤销。重复和过期事件同样确认。

业务查询使用 `public.codenexus_v2_learning_results(submission_id, result)`，`result` 为 JSONB 判决字符串。该视图在同一语句快照内读取已追平且未撤销的投影。尚无投影或仍有待确认判题事件时，改读 `codenexus_v2_all_tasks` 的非空结果。两个分支互斥，重判等待期间提交从结果中消失。按提交 ID 的部分索引只覆盖待确认的两类事件。

迁移 v6 同时为错题本增加 `user_managed`，历史行与省略该列的新行默认为 true，自动同步写入时显式指定 false。

## PostgreSQL 验证

分别为以下测试提供独立空库，使用 `CODENEXUS_TEST_DATABASE_URL` 指定连接。

```sh
cargo test --test outbox_delivery -- --ignored
cargo test --test schema_migrations -- --ignored
```

运维示例 `codenexus-events --status`、`codenexus-events --prune --retention-days 30 --batch-size 256`。
