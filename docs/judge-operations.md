# 按提交编号查询和重判

后端用 `Store::session_principal` 解析会话，再将返回的 `Principal` 传给两个运维接口。服务启动时先调用 `Store::init`。校级权限沿用 `set_school_admins` 的授权，`OperationScope::School(school_id)` 只覆盖该校课堂作业。公开练习、比赛以及跨校支持使用 `OperationScope::Site`，由可信账号配置入口调用 `set_site_operator(teacher_id, true)` 单独授权给教师。传入 `false` 撤销站点权限。学生、普通教师、停用账号均无法执行这些操作。

| `Store` 方法 | 后端处理 |
| --- | --- |
| `operational_submission(actor, scope, id)` | 根据原编号返回 `queued`、`running`、`finished` 或 `system_error`，含领取次数、当前结果、重判次数、累计系统故障次数和最近一次故障。已授权但找不到编号或编号超出所选学校范围时返回 `Ok(None)`。 |
| `rejudge_submission(actor, scope, id, key)` | 重判原提交绑定的题目版本。首次记录返回 `Requeued`。同一操作人对同一编号重试同一 `key` 返回 `AlreadyRequested`，可按成功处理。`NotFound` 表示在授权范围内找不到编号。权限拒绝返回 `Err`。 |

后端为一次重判操作生成一个请求键，在网络重试时复用。支持 1 到 128 字节的 ASCII 字母、数字和 `-_.`。重判保留原编号、源码、提交时间和赛内身份。数据库在同一事务中记录操作并收回旧租约。任务等待新结果期间，课堂成绩显示待判，公开通过数和比赛榜单按当前仍然有效的判定计算。

Worker 将基础设施故障归为 `compiler_infrastructure` 或 `execution_infrastructure`，写回对同一领取幂等。历史 Worker 只保留 `system_error` 时，查询返回 `unspecified`，故障时间为 `None`。学生的编译错误由判题结果 `compilation_error` 表示，运维故障计数只记录系统错误。

使用专用空 PostgreSQL 库验收。测试运行真实 Worker 并模拟 Docker 命令缺失，同时覆盖学校边界、并发重判、旧租约、故障记录、公开通过数、课堂成绩和缓存榜单的更新。

```sh
cargo test --test judge_operations -- --ignored --nocapture
```

上述命令从 `CODENEXUS_TEST_DATABASE_URL` 读取数据库连接。

## 子任务计分

教师用 `Store::save_problem_draft_with_scoring` 保存题面、隐藏用例、资源限制和 `Subtask` 列表，再用 `publish_problem_draft` 发布指定版本。可信题包导入可调用 `Store::publish_judge_package`。部署支持子任务的 Worker 后再开放这类题目。

每个子任务指定连续的 `case_count` 个用例和 `score_basis_points` 权重。权重总和为 10000，100 个基点等于 1 分。例如，3 个用例可以分为前 2 个占 6000 基点、最后 1 个占 4000 基点。每组所有用例通过时得到该组全分。各组独立计分。整题通过记为 AC，部分分随遇到的首个失败判定一起返回。编译错误得 0 分，系统故障返回空分数。空子任务列表按整题 AC 得满分处理。

个人状态、批量查分、提交历史、课堂成绩和运维查询都返回 `score_basis_points`。课堂分别选取截止前和截止后得分最高的提交，同分取最早提交。公开成长只计 AC。`codenexus_v2_all_tasks.score_basis_points` 提供相同的有效分数，可供按分数排榜的赛制使用。

```sh
python3 scripts/verify_core.py --only subtask_runtime
```
