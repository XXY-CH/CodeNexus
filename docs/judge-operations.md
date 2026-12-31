# 按提交编号查询和重判

后端用 `Store::session_principal` 解析会话，再将返回的 `Principal` 传给运维接口。服务启动时先调用 `Store::init`。校级权限沿用 `set_school_admins` 的授权，`OperationScope::School(school_id)` 只覆盖该校课堂作业。公开练习、比赛以及跨校支持使用 `OperationScope::Site`，由可信账号配置入口调用 `set_site_operator(teacher_id, true)` 单独授权给教师。传入 `false` 撤销站点权限。学生、普通教师、停用账号均无法执行这些操作。

| `Store` 方法 | 后端处理 |
| --- | --- |
| `operational_submission(actor, scope, id)` | 根据原编号返回 `queued`、`running`、`finished` 或 `system_error`，含领取次数、当前结果、重判次数、累计系统故障次数和最近一次故障。已授权但找不到编号或编号超出所选学校范围时返回 `Ok(None)`。 |
| `rejudge_submission(actor, scope, id, key)` | 使用该提交当前的判题版本重判。首次记录返回 `Requeued`。同一操作人对同一编号重试同一 `key` 返回 `AlreadyRequested`，可按成功处理。`NotFound` 表示在授权范围内找不到编号。权限拒绝返回 `Err`。 |
| `rejudge_with_correction(actor, scope, request)` | 在指定场景中，把绑定 `original_revision` 的该题提交切换到另一个已发布的 `judge_revision`，并批量重判。 |

后端为一次重判操作生成一个请求键，在网络重试时复用。支持 1 到 128 字节的 ASCII 字母、数字和 `-_.`。重判保留原编号、源码、提交时间和赛内身份。数据库在同一事务中记录操作并收回旧租约。任务等待新结果期间，课堂成绩显示待判，公开通过数和比赛榜单按当前仍然有效的判定计算。

Worker 将基础设施故障归为 `compiler_infrastructure` 或 `execution_infrastructure`，写回对同一领取幂等。历史 Worker 只保留 `system_error` 时，查询返回 `unspecified`，故障时间为 `None`。学生的编译错误由判题结果 `compilation_error` 表示，运维故障计数只记录系统错误。

使用专用空 PostgreSQL 库验收。测试模拟执行基础设施故障，同时覆盖学校边界、并发重判、旧租约、故障记录、公开通过数、课堂成绩和缓存榜单的更新。

```sh
cargo test --test judge_operations -- --ignored --nocapture
```

上述命令从 `CODENEXUS_TEST_DATABASE_URL` 读取数据库连接。

## 核验原生判题隔离

按[原生节点说明](native-judge.md)准备工具链和 cgroups v2 委派，执行 `codenexus-worker --check-sandbox` 和 `codenexus-worker --check-languages`。C、C++、Java、Go、Rust 编译预算由 `CODENEXUS_COMPILE_TIMEOUT_SECS` 控制，默认 15 秒，限制在 1 到 30 秒。编译超时返回 `compilation_error` 和含语言、阶段、预算的诊断。执行阶段超时返回 `time_limit_exceeded`。

## 按校正版批量重判

`CorrectionRequest.context` 支持公开练习、一个课堂作业或一场比赛。站点运维可处理三类场景。校级管理员只能处理本校作业，目标题包须已公开、由操作人发布，或为该作业绑定的原版。公开练习支持已被更新版本替代的公开版本。比赛中的正式提交和赛后补题均使用相同校正版，榜单仍按正式提交计分。

题面版本和交卷记录保留原绑定。`operational_submission` 的 `revision` 和 `judge_revision` 分别表示提交时绑定和实际判题版本。为同场景、同原版收到的新提交直接使用校正版。校正事务会保留原判定和分数的审计记录并收回旧租约。新结果写回前，旧结果停止参与成绩和榜单计算。

首次校正时，`expected_judge_revision` 填原版。后续校正填当前判题版本。`RevisionChanged` 表示请求基于过期版本。`Requeued { submissions }` 返回入队数量。同一操作人以同一个 `key` 和相同参数重试会得到 `AlreadyRequested { submissions }`，返回首次入队数量。重复使用同一个键提交其它参数会报错。`NotFound` 表示场景或版本超出授权范围，或对应记录不存在。

```sh
python3 scripts/verify_core.py --only judge_corrections
```

## 题包大小

教师发布、可信导入和 UOJ 激活支持每个版本 1–256 组隐藏用例。每组的输入与预期输出分别最多 16 MiB，全包合计最多 128 MiB（覆盖 NOI/CSP 规模测试数据）。字节按 UTF-8 编码计算，数据禁止 NUL 字节。数据库初始化会为已发布版本生成逐用例记录，worker 按下标从提交的有效评测版本读取单组数据。

普通文本判题允许选手 stdout 达到 16 MiB（与 `MAX_CASE_BYTES` 一致），超过时返回 OLE；文件 I/O 自动挂载 64 MiB `/tmp` 并放宽 `fsize` 至 32 MiB。stderr、公开样例执行和 Special Judge 的选手 stdout 上限为 64 KiB，交互评测每个方向最多传输 64 KiB。Special Judge 和交互器接收的私有输入与预期输出遵循题包上限。

## 子任务计分

教师用 `Store::save_problem_draft_with_scoring` 保存题面、隐藏用例、资源限制和 `Subtask` 列表，再用 `publish_problem_draft` 发布指定版本。可信题包导入可调用 `Store::publish_judge_package`。部署支持子任务的 Worker 后再开放这类题目。

每个子任务指定连续的 `case_count` 个用例和 `score_basis_points` 权重。权重总和为 10000，100 个基点等于 1 分。例如，3 个用例可以分为前 2 个占 6000 基点、最后 1 个占 4000 基点。每组所有用例通过时得到该组全分。各组独立计分。整题通过记为 AC，部分分随遇到的首个失败判定一起返回。编译错误得 0 分，系统故障返回空分数。空子任务列表按整题 AC 得满分处理。

个人状态、批量查分、提交历史、课堂成绩和运维查询都返回 `score_basis_points`。课堂分别选取截止前和截止后得分最高的提交，同分取最早提交。公开成长只计 AC。`codenexus_v2_all_tasks.score_basis_points` 提供相同的有效分数，可供按分数排榜的赛制使用。

```sh
python3 scripts/verify_core.py --only subtask_runtime
```

## 逐用例记录

正式 Worker 将逐用例记录与本次尝试的最终判定一起提交。记录中的 `revision` 是实际评测版本。尝试序号与判题租约一致，过期或已收回的租约无法追加记录。重判保留旧尝试供授权教师或运维查询。

每组记录满分 `possible_basis_points` 和本组所得分 `earned_basis_points`。系统故障或编译中止时，未完成组的所得分为 `null`。用例索引和组索引均从 0 开始。每个用例有 `judged` 或 `skipped` 状态。跳过用例的判定、耗时和峰值内存均为 `null`。记录中只有判定、分数和计量值，没有隐藏输入、参考答案、选手输出或评测程序日志。

`elapsed_ms` 是 Worker 观测的执行耗时，含启动沙箱。交互判题从双方就绪开始。`learner_wall_ms` 从选手进程启动前计至观测到退出或超时，包含等待。`cpu_time_us` 为选手组完整 CPU 总量，`peak_memory_bytes` 取自 `memory.peak`。`judged_cpu_time_us` 是启动选手后用于判限的 CPU 增量。普通题和 SPJ 的墙钟保护为该语言实际时限的 3 倍加 500 ms。时限随题目版本保存，详见[九语言标定表](native-judge.md)。编译、独立 Checker 与交互器分别在自己的资源组运行。历史记录、跳过、仅提交答案或提前终止的用例可能出现 `null` 指标。

学生详情接口只返回自己的当前已完成尝试。比赛详情在赛后解榜开放，未设冻结的比赛在结束后开放。升级前只有总判定的旧尝试、仍在排队或运行的尝试及无权访问的详情均返回 404。作业教师、比赛组织者和具备权限的运维可按提交查阅各自范围内已记录的历史尝试。

## 并发与回收

常驻 Worker 通过 PostgreSQL LISTEN/NOTIFY 等待任务，每秒复查过期租约。并发提交数和组内并行度分别由 `CODENEXUS_WORKER_CONCURRENCY` 和 `CODENEXUS_CASE_CONCURRENCY` 控制。每例完成后清空并删除 cgroup，缓存的只读编译产物由进程限量保留。配置范围和验证方法见[原生节点说明](native-judge.md)。

## 扩展判题模式与合规备份

- **NOI/CSP 文件 I/O、提交答案与 Subtask DAG**：题目版本支持 `io_mode = "file"`（所有 9 种语言统一写入 `/tmp/<name>.in` 与读取 `/tmp/<name>.out`）、`answer_only` 提交答案直接比对、`Subtask.depends_on` 依赖图及纯 Rust `.zip` 测试包上传/导出（`/v2/teacher/problems/{id}/testdata.zip`）。
- **合规审计导出与 PostgreSQL 备份**：站级运维可通过 `GET /v2/ops/audit-export?format=csv|json` 导出跨 6 类审计表的统一合规日志；数据库定时逻辑备份与校验恢复流程见 [PostgreSQL 备份与恢复手册](backup-and-recovery.md)。
