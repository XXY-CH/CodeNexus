# 在后端使用 CodeNexus V2 Core

把 `codenexus-core` 作为 Rust 依赖。HTTP 服务 `codenexus-status` 已提供公开刷题和本人查分路由。课堂、比赛及管理路由可直接调用下表中的 Rust 接口。UI 可以独立开发。

```toml
[dependencies]
codenexus-core = { path = "../CodeNexus" }
```

## 启动和登录

准备一个 PostgreSQL 16 数据库，并在环境中提供 `CODENEXUS_DATABASE_URL`。在内核仓库运行以下命令。`codenexus-init` 会在同一事务中升级 schema，可重复运行。

```sh
cargo build --locked --release --bins
target/release/codenexus-init
target/release/codenexus-status
```

另起进程运行 `target/release/codenexus-worker`。它从相同数据库接任务。`CODENEXUS_PYTHON_IMAGE` 指向本地 Python 镜像。负责 C++ 的 Worker 还需设置 `CODENEXUS_CPP_IMAGE`，值为本地镜像 ID 或带摘要的镜像引用。`CODENEXUS_WORKER_CONCURRENCY` 控制判题并发。运行 Docker 的权限只需授予实际执行程序的进程。

数据库保存正式提交语言配置。新数据库和首次迁移到该配置的数据库默认启用 Python。部署 C++ Worker 后，在同一数据库运行 `codenexus-init --enable-cpp`，随后用该 Worker 的环境运行 `codenexus-worker --check-languages` 来编译及执行探针。探针检查指定 Worker 环境覆盖当前启用的语言。要同时验证运行中的消费者和队列链路，通过公开 API 提交一份针对已知题目的 C++ 答案并等待判定。可在升级已有 C++ 部署时随迁移运行 `codenexus-init --enable-cpp`，继续接收新 C++ 提交。

`GET /v2/judge/languages` 和 `Store::enabled_judge_languages` 读取当前配置。公开练习、课堂、比赛及批量正式提交均使用该配置。运行 `codenexus-init --disable-cpp` 后，C++ 新提交立即停止受理，原请求可用同一收件信息重试。已有任务及重判依旧由配置了 C++ 镜像的 Worker 处理。

`Store` 使用同步 PostgreSQL 连接。异步后端可在有界阻塞线程池内复用连接，把容器执行和外部模型调用放在独立任务中。下面的例子演示处理一个已经携带会话令牌的请求。

```rust
use codenexus_core::runtime::{store::{CatalogFilter, CatalogPage, Store}, Result};

fn my_catalog(store: &mut Store, bearer: &str) -> Result<Option<CatalogPage>> {
    let Some(me) = store.session_principal(bearer)? else { return Ok(None) };
    store.public_catalog(&me, &CatalogFilter::default(), 25).map(Some)
}
```

学生自助注册走 `register_student`，登录走 `open_session`，退出走 `close_session`。每次用户请求都从令牌解析 `Principal`。教师建号、设置校级管理员和授予站点运维权限属于可信配置操作。所有普通教师、校级管理员和站点运维教师在登录层都使用 `Role::Teacher`。

## 可调用入口

以下未注明类型的方法均属于 `runtime::store::Store`。完整签名和返回类型可用 `cargo doc --locked --no-deps --open` 查看。

| 后端场景 | Rust 调用及行为 |
|---|---|
| 题库及成长 | `guest_catalog`、`public_catalog`、`public_problem` 支持公开题面与筛选。`public_solved_by_difficulty`、`public_solved_count` 和 `progression::user_level` 计算个人分布与等级。`save_problem`、`saved_problems` 及 `create_problem_list` 管理收藏和个人题单。 |
| 教师出题 | `save_problem_draft_with_limits`、`save_problem_draft_with_scoring`、`publish_problem_draft`、`set_problem_publication`。新版本保留原题面、测试数据和限额，课堂作业和比赛仍指向绑定时的版本。 |
| 读题与 IDE | 按请求场景调用 `scoped_problem`。试跑用 `prepare_scoped_sample` 选择服务器持有的公开样例，将 `PreparedSample::execute` 放入执行池，再 `save_sample_result`。学生凭试跑编号用 `sample_result` 读取结果。 |
| 正式提交与回访 | 公开练习用 `submit_public_practice`，并发 HTTP 交题还可用 `submit_practice_batch`。学生通过 `status`、`submission_history`、`own_submission_source` 读取自己的判定、历史和源码。`own_compilation_diagnostic` 返回当前已判编译错误的限长消息，重判排队后原消息即时不可见。 |
| 分班与作业 | `initialize_roster`、`promote_roster`、`regroup_roster` 管理学年名册。学生和任课老师用 `my_classes`、`my_assignments`、`assignment_detail` 发现班级和作业。教师用 `publish_roster_assignment` 发布，学生用 `enqueue_assignment` 交题、`my_assignment_grade` 查个人成绩。 |
| 成绩与教学 | `assignment_report`、`assignment_submission_history`、`assignment_submission_source` 使用发布时的教师授权。`export_assignment_grades_csv` 导出成绩。`assignment_analysis` 可接受 `InsightProvider` 生成教学建议。`similarity::compare_problems` 比较同语言参考解的语法结构。 |
| 比赛 | `publish_contest_with_options`、`contests`、`contest_info`、`register_contest`、`contest_problems`、`enqueue_contest`、`contest_scoreboard`、`unfreeze_contest`。比赛收件时间由数据库确定。详见[ACM 与 IOI](contest-core.md)。 |
| 运维与迁移 | `operational_submission`、`rejudge_submission` 供获授权教师定位和重判。`legacy_history` 读取本人映射到当前公开题的历史记录。详见[重判](judge-operations.md)和[改造版 UOJ 迁移](uoj-import.md)。 |

课堂和比赛正式交题时，后端按会话身份和场景取固定版本，构造 `AuthorizedProblem`，再用 `ide::submit` 生成 `FormalSubmission`。课堂收件时间和 `JobReceipt` 编号由可信后端确定，重试复用同一收件信息。分别交给 `enqueue_assignment` 或 `enqueue_contest` 再次核验成员、场景和版本。公开 HTTP 请求始终使用带当前发布检查的 `submit_public_practice` 或其合批入口。`enqueue`、`enqueue_public_batch` 则接收由可信服务完成授权的任务。

新作业或比赛只能绑定当前公开版本、教师本人已发布的版本，或可信后端通过 `set_legacy_problem_grant(problem, revision, teacher, true)` 授权的无作者旧版本。该配置仅用于运维，按教师和版本授权，同时允许具备原有校级校正权限的教师选择该版本作为判题版本。用 `false` 撤销授权。授权或撤销都不会修改题目作者、公开目录和已有绑定。已有绑定仍按原场景控制读题与提交，原样重试发布仍可成功。

## 应答与验收

`GET /v2/submissions/{id}/details` 返回本人的当前判题明细，包括实际评测版本、逐组得分、测试点判定和可获得的耗时、峰值内存。详情尚未生成、旧版记录缺少逐点数据，或调用人没有查看权限时返回 404。比赛期间按赛事可见性规则控制。批量校正接口及指标口径见[判题运维](judge-operations.md)，限定参赛范围见[赛事接口](contest-core.md)。

升级上一交付版可在构建 release 二进制后运行 `python3 scripts/verify_v2_upgrade.py`。脚本需要 Git 中的 `ae659f2` 历史，使用临时 PostgreSQL 验证重复升级、旧成绩与排队任务。

`session_principal` 返回 `None` 时答 401。按身份读取对象返回 `Ok(None)` 时答 404。公开交题 `PracticeReceipt::Queued` 对应 202，`Conflict` 对应 409，`Invalid` 对应 400，`Unpublished` 对应 404，`LanguageDisabled` 对应 422。数据库连接故障或服务过载可答 503。部分教师写接口当前使用 `runtime::Result` 报告校验和授权失败，错误文本是诊断信息。后端对外定义自己的稳定错误码。

本地功能验收用临时数据库和实际 Worker。脚本会加载仓库内的 UOJ DDL 与合成数据，结束后清理容器。所需本地镜像、默认标签和可覆盖的环境变量见 `scripts/verify_core.py`。300 并发和 3 万连接的负载试验有独立命令。

```sh
python3 scripts/verify_core.py
python3 scripts/verify_core.py --only uoj_activation
```

[公开 HTTP 请求格式和性能](practice-acceptance.md) · [完整场景与验收边界](oj-scenario-audit.md)
