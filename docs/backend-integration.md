# 在后端使用 CodeNexus V2 Core

浏览器通过 `codenexus-web` 同源入口接入；Web 前端使用的路由、请求示例和 Cookie 约定见[后端 API](backend-api.md)、[OpenAPI](openapi.yaml) 与 [Web 前端指南](frontend-guide.md)，Core 领域模型与结构见 [Core 内核文档](core-overview.md)。本页以下内容用于直连 Hyper 服务与开发新的后端路由。

现有 HTTP 服务 `codenexus-status` 提供学生注册、登录、公开题库、公开交题、本人查分与判题详情、个人历史与等级，以及启用语言查询。[公开刷题验收](practice-acceptance.md#学生刷题)列出了请求参数和响应。注销、收藏与题单、源码回访、IDE 试跑、课堂、比赛和管理由后端通过 Rust 接口接入。

```toml
[dependencies]
codenexus-core = { path = "../CodeNexus" }
```

## 本地启动与验收

单教师从源码启动时使用[单库五服务配置](v2.0.0-refactor.md)。Redis 缓存和四库 Streams 分别由 `--with-redis` 和 `--cluster` 启用。v2.0.2 使用迁移 12，先升级数据库以及原生工具链中的 Rust 监督器，再启动 Worker 和 Samples。

在[已装配的原生 Linux 节点](native-judge.md)中使用稳定版 Rust、Python 3 和 Docker 提供的临时 PostgreSQL 16。脚本初始化数据库并启动 HTTP 服务，使用真实 Python Worker 验证错误答案和正确答案，退出时清理临时库。

```sh
docker pull postgres:16-alpine
cargo build --locked --release --bins
python3 scripts/verify_personal_http.py
```

开发后端时，准备一个自己的 PostgreSQL 16 数据库，将 `CODENEXUS_DATABASE_URL` 设置为该数据库的连接串。初始化可重复运行，每次在同一事务中升级 schema。服务默认监听 `127.0.0.1:8081`，可用 `CODENEXUS_STATUS_BIND` 修改。

```sh
: "${CODENEXUS_DATABASE_URL:?请先设置开发数据库连接串}"
export CODENEXUS_DATABASE_URL
target/release/codenexus-init
target/release/codenexus-status
```

在另一个终端为 Worker 设置指向同一数据库、使用判题角色的 `CODENEXUS_DATABASE_URL`，再运行以下命令。

```sh
target/release/codenexus-worker --check-sandbox
target/release/codenexus-worker
```

默认地址下，`curl -fsS http://127.0.0.1:8081/healthz` 检查 HTTP 进程，`curl -fsS http://127.0.0.1:8081/v2/judge/languages` 检查服务能读取数据库语言配置。全新库默认返回 `{"languages":["python3"]}`，题库需由可信配置端发布后才能交题。确认 Worker 可消费任务时，按[公开交题请求](practice-acceptance.md#学生刷题)向已发布题目提交已知答案，凭回执的 `submission_id` 查到终态和预期得分。

## 判题语言

完整节点需要同时配置 `CODENEXUS_NATIVE_ROOTFS`、`CODENEXUS_NATIVE_GCC_ROOTFS`、`CODENEXUS_NATIVE_FULL_ROOTFS`、`CODENEXUS_NSJAIL` 与 `CODENEXUS_CGROUP_ROOT`。`CODENEXUS_WORKER_CONCURRENCY` 控制并发提交，`CODENEXUS_CASE_CONCURRENCY` 控制同组内并行测试点数。

题目版本保存基础 CPU 毫秒数和 `time_policy`。`uniform` 采用统一预算，`language_v1` 由服务端计算每种语言的有效时限。浏览器和其他客户端可直接读取题目详情中的 `language_time_ms`，缺失时使用 `limits.time_ms`。[出题 API](backend-api.md#教师出题)

数据库保存正式提交语言配置。新数据库和首次迁移到该配置的数据库默认启用 Python。部署 C++ Worker 后，在同一数据库运行 `codenexus-init --enable-cpp`，随后用该 Worker 的环境运行 `codenexus-worker --check-languages` 来编译及执行探针。探针检查指定 Worker 环境覆盖当前启用的语言。要同时验证运行中的消费者和队列链路，通过公开 API 提交一份针对已知题目的 C++ 答案并等待判定。可在升级已有 C++ 部署时随迁移运行 `codenexus-init --enable-cpp`，继续接收新 C++ 提交。

`GET /v2/judge/languages` 和 `Store::enabled_judge_languages` 读取当前配置。公开练习、课堂、比赛及批量正式提交均使用该配置。运行 `codenexus-init --disable-cpp` 后，C++ 新提交立即停止受理，原请求可用同一收件信息重试。已有任务及重判依旧由配置了 C++ 工具链的 Worker 处理。

## 会话与 Rust 调用

`Store` 使用同步 PostgreSQL 连接。异步后端可在有界阻塞线程池内复用连接，把沙箱执行和外部模型调用放在独立任务中。下面的例子演示处理一个已经携带会话令牌的请求。

```rust
use codenexus_core::runtime::{store::{CatalogFilter, CatalogPage, Store}, Result};

fn my_catalog(store: &mut Store, bearer: &str) -> Result<Option<CatalogPage>> {
    let Some(me) = store.session_principal(bearer)? else { return Ok(None) };
    store.public_catalog(&me, &CatalogFilter::default(), 25).map(Some)
}
```

学生自助注册走 `register_student`，登录走 `open_session`，退出走 `close_session`。每次用户请求都用 `session_principal` 从令牌解析 `Principal`，身份、角色或权限均以服务端查询结果为准。教师建号、设置校级管理员和授予站点运维权限属于可信配置操作。所有普通教师、校级管理员和站点运维教师在登录层都使用 `Role::Teacher`。[认证并发及反代配额](practice-acceptance.md#登录与注册流量)适用于现有 HTTP 的注册和登录入口。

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

新赛事的逐名邀请须对应已启用的学生账号。升级后，旧赛事的逐名邀请资格进入待确认状态，既有报名、提交和成绩仍保存在数据库中。赛事组织者用 `pending_contest_invitations` 获取待确认者，核实身份后用 `confirm_contest_invitation` 恢复资格。挂起期间，按当前有效资格计算参赛访问和正式榜单。[赛事资格与可见性](contest-core.md)列出了名册及旁观等情况。

构建 release 二进制后，运行 `python3 scripts/verify_v2_upgrade.py` 从 `ae659f2` 和 `c047cce` 的历史 schema 复跑升级。脚本需要这两个 Git 对象、临时 PostgreSQL 和 Python 判题环境，验证迁移 12、统一时限兼容、重复初始化、旧判定保留、旧任务出分，以及旧邀请挂起且报名记录保留。使用 `python3 scripts/verify_core.py --only contest_eligibility` 验证邀请确认后的资格恢复。

`session_principal` 返回 `None` 时答 401。按身份读取对象返回 `Ok(None)` 时答 404。公开交题 `PracticeReceipt::Queued` 对应 202，`Conflict` 对应 409，`Invalid` 对应 400，`Unpublished` 对应 404，`LanguageDisabled` 对应 422。数据库连接故障或服务过载可答 503。部分教师写接口当前使用 `runtime::Result` 报告校验和授权失败，错误文本是诊断信息。后端对外定义自己的稳定错误码。

`python3 scripts/verify_backend.py --full` 组合校验迁移、权限、业务域、故障演练和四库 Compose 九语言 API。使用具备委派、工具链及 PostgreSQL 测试账号的 Linux 节点时可附加 `--require-native`。其他平台可单独在 Linux 执行 `scripts/verify_native.py`，核实 CPU 截止、墙钟保护、编译诊断和 Samples 请求截止时间。

本地功能验收用临时数据库和实际 Worker。脚本会加载仓库内的 UOJ DDL 与合成数据，结束后清理容器。所需本地镜像、默认标签和可覆盖的环境变量见 `scripts/verify_core.py`。300 并发和 3 万连接的负载试验有独立命令。

```sh
python3 scripts/verify_core.py
python3 scripts/verify_core.py --only uoj_activation
```

[公开 HTTP 请求格式和性能](practice-acceptance.md) · [完整场景与验收边界](oj-scenario-audit.md)
