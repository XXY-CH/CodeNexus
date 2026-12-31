# CodeNexus V2 Core 内核文档

`codenexus-core` 是 CodeNexus V2 的 Rust 领域内核与运行时库，向上提供账号会话、学年名册、题库与版本、判题队列与九语言 Linux 原生执行器、公开样例试跑、班级作业与教学分析、ACM/IOI 赛事计分、参考解结构相似度以及 UOJ 迁移能力。

完整 Rust 公共类型与函数签名见 [Rust Core API 参考](core-api.md)，服务端集成与本地验收流程见 [后端集成说明](backend-integration.md)。

## 提交状态与容量

对初始化好的数据库设置 `CODENEXUS_DATABASE_URL`，运行 `cargo run --release --locked --bin codenexus-status`。默认监听 `127.0.0.1:8081`。使用 `GET /v2/submissions/{id}/status` 并提供 `Authorization: Bearer <session-token>`。服务按当前会话和提交所有者查库，成功时返回状态与分数；无效会话返回 401，找不到本人提交返回 404，队列满或数据库暂不可用返回 503。健康探针 `/healthz` 仅检查进程可响应。面向外部使用时，TLS 由入口代理提供。

多名学生同时轮询时，`PollDispatcher` 用有界队列将独立请求合并为一次批量查询。默认查分服务使用 4 个数据库连接、最多 256 条一批、40,000 个请求队列槽位，另有连接和在途字节限制。对已验证并构造好的公开练习交题，可通过 `Store::enqueue_public_batch` 一次原子写入最多 300 份；课堂、比赛及单份提交仍用各自原有入口。

实测条件与验收范围见 [HTTP 连接压测](status-http-benchmark.md)、[内核性能对照](performance.md)、[用户场景验收范围](oj-scenario-audit.md) 与 [混合负载验收](mixed-load.md)。

用 `cargo test --locked` 可验证领域规则、Python/C++ 解析器和模型适配器的本地 HTTP 通信。

## 年级、分班与任课老师

登录仅接受已启用的学生或老师账号。可信配置端调用 `Store::create_account` 建立账号。登录调用 `open_session` 校验 Argon2id 密码并签发有效期 12 小时的令牌。数据库仅保存令牌摘要；接入服务每次请求用 `session_principal` 得到当前身份，通过 `close_session` 注销。禁用账号或重设密码会撤销所有旧会话。

如启用 `CODENEXUS_SESSION_PEPPER`，应为签发、鉴权、批量查分和批量交题服务部署相同的密钥。新会话以 HMAC-SHA256 摘要存储，已有 SHA-256 会话可继续使用到过期或撤销。有关迁移的 PostgreSQL 回归可用 `python3 scripts/verify_core.py --only session_pepper` 运行。

管理员属于教师。账号库里的 `admin` 和 `teacher` 均登录为 `Role::Teacher`。可信配置端通过 `Store::set_school_admins` 保存本校管理员名单。管理端调用 `initialize_roster`、`regroup_roster`、`promote_roster` 创建数据库名册、重新分班和升年级，事务内核验学校授权、账号角色和启用状态。撤权后再次操作时会使用更新后的名单。教师报告始终按所选学年的任课关系读取。

学校按学年和年级发布学生、班级与老师的名册。学年使用起始年份（如 2026 表示 2026–2027 学年）。高一可设 1、2、…、14 等数字班；高一升高二时按完整分班名单把每名学生分到一个选考班（A1、A2…）或学考班（B1、B2…）。新名单同时指定各班的任课老师，一位老师可教多个班，一个班可有多位老师。

例如高一 1 班的甲、乙，下一学年可以分别进入 A1 和 B1，来自 2 班的丙也可加入 A1。高二升高三默认沿用 A/B 班号，新学年的任课老师单独指定。历史查询使用对应学年的名册。写入作业提交时使用名册返回的 `class_id`；教师查询报告时使用 `assignment::teacher_classroom_report` 校验该学年的任课关系。名册按学年持久保存，数据库重连后可重新加载。

## IDE 与提交结果

服务层用 `Store::prepare_scoped_sample` 按身份、场景和题目版本选择公开样例。在具备 nsjail 和 cgroups v2 委派的 Samples 节点调用 `PreparedSample::execute`，用 `save_sample_result` 保存反馈。本人可凭试跑编号通过 `sample_result` 读取期望输出、实际输出、编译诊断及首个不同行。每项预览最多 4 KiB，行号按完整输出计算。

正式提交固定源码、语言、题目版本和接收时间。公开练习、课堂作业与比赛使用持久队列。`Store::status` 返回本人的状态与分数，`own_compilation_diagnostic` 返回当前判题尝试的编译诊断。

## Linux 原生判题和时限

部署时以迁移账号运行 `codenexus-init`，v2.0.2 对应核心迁移 12。`Store::publish` 固定题号、版本和测试数据，`Store::publish_judge_package` 还可指定资源与子任务。服务端将 `ide::submit` 返回的正式提交传给 `Store::enqueue`。数据库在同一事务中写入提交和任务，提交后通过 PostgreSQL 通知唤醒 Worker。

`ExecutionLimits::default()` 为 2000 ms、128 MiB 和统一时限。`TimePolicy::LanguageV1` 按语言计算每例 CPU 预算，含启动补偿，封顶 10000 ms。正式判题使用有效评测版本。样例使用所选题面版本，Hack 分别解析参考解和目标程序的预算。原生监督器返回判限用的 `judged_cpu_time_us`，另记录整组 `cpu_time_us` 和 `learner_wall_ms`。[资源口径与标定表](native-judge.md)

独立节点需要专用 Linux 主机或 VM、nsjail、受信任工具链和 cgroups v2 委派。Compose 的外层 Worker 和 Samples 持有高权限。两者以独立 jail 执行编译器、选手和评测程序。成功编译的产物以只读方式在同一进程内复用。配置工具链、权限与服务数据库连接后运行以下命令。[原生节点装配](native-judge.md)

```sh
target/release/codenexus-worker --check-sandbox
target/release/codenexus-worker --check-languages
target/release/codenexus-worker
```

`--once` 最多处理一份提交，`--drain` 处理当前可领取任务。`CODENEXUS_WORKER_CONCURRENCY` 控制并发提交数（1–64，独立进程默认 1，Compose 默认 2）。`CODENEXUS_CASE_CONCURRENCY` 控制同组每批测试点数（1–8，默认 2）。每路提交持有一条数据库连接，同组内按原序归并，后续子任务遵循依赖。单进程最多同时调度 64 个测试点。

新建独立数据库默认开放 Python，Compose 初始化开放九种语言。完整原生节点支持 C11、C++17、C++20、Java 21、Rust、Go、Node.js、Python 3 和 PyPy 3。Worker 按已配置工具链领取任务，编译器与选手程序分别计量。验收入口见[后端集成](backend-integration.md)。

## 班级作业判题和成绩单

任课老师用 `Store::publish_roster_assignment` 按学校、年级、学年和班号从持久名册发布作业，同时保存截止时间和当学年的师生名册快照。学生通过 `Store::enqueue_assignment` 提交，服务端校验作者、班级成员身份、作业和题目版本。公开练习与作业共用判题队列，各自核算成绩。

任课老师通过 `Store::assignment_report` 获取全班成绩，包括未交、待判、系统错误，以及按时和迟交两组中的最佳有效提交。以服务端收件时间判定截止，恰好在截止时收到也算按时。重新连接数据库后仍可查询。成绩报告使用发布时的名册，后续分班不改变历史作业的归属。

在另一独立空测试库中运行 `cargo test --locked --test classroom_runtime classroom_runtime_postgres_docker -- --ignored --exact`，可验证从发布、并发交题到 Worker 判分和教师查分的流程。

## ACM 与 IOI 比赛

老师通过 `Store::publish_contest_with_options` 发布起止时间、可选封榜时间、赛制及固定题目版本。学生通过 `register_contest` 报名；`enqueue_contest` 按数据库收件时间区分赛时提交与赛后补题。比赛提交复用持久判题队列，单独计分。

`contest_scoreboard` 供组织老师和已报名学生查询。ACM 按解题数降序、总罚时升序排名，同分并列；每题只取首次通过，罚时为开赛至该次收件的整分钟数加此前每次有效失败的 20 分钟，系统异常和待判不计入罚时。冻结期间，学生榜只统计封榜前收到的提交，老师可查全榜；比赛结束后由组织老师调用 `unfreeze_contest` 解榜，补题保留提交结果，不改正式排名。IOI 及参赛资格细节见 [赛事内核规则](contest-core.md)。

比赛集成验收使用独立空 PostgreSQL 数据库和具备 Python 工具链的原生节点，运行 `cargo test --locked --test contest_runtime -- --ignored`。吞吐对照工具见 `scripts/bench_worker.py --help`。

## 分析课堂的出题偏向

服务层先验证调用者有权读取该班级与作业，再传入完整题单和当前提交。出题分布包含无人尝试的题目；通过情况按学生与题目组合去重。一道题可以有多个标签，因此各标签的题数相加可能大于作业的题数。这里的学习者分母是实际有判定的学生，统计不能直接代表全班掌握率。

```rust
use codenexus_core::{assignment::classroom_report, classroom::{analyze, ClassroomProblem}};

let problems = [ClassroomProblem {
    problem_id: "p1".into(),
    tags: vec!["dynamic_programming".into()],
}];
let counts = classroom_report("class-1", "week-1", &problems, [])?;
let report = analyze(counts, None);
assert_eq!(report.aggregate.tags[0].counts.problem_count, 1);
assert_eq!(report.aggregate.tags[0].counts.attempt_count, 0);
# Ok::<(), codenexus_core::classroom::AggregateError>(())
```

配置模型时，向 `OpenAiProvider::new` 传入完整的 Chat Completions 地址、模型名、可选密钥和超时，再调用 `analyze(counts, Some(&provider))`。这是阻塞式接口，异步服务应在阻塞任务中调用。服务端发送受控标签与计数，返回结果含教学建议和证据编号。其他供应商可以实现 `InsightProvider`。调用失败时，报告中包含原始统计和错误状态。

## 比较题目的参考解

`similarity::compare_problems` 接受两道题各自的一组参考解，使用 Tree-sitter 解析同语言的 Python 或 C++ 代码，比较有序语句片段、运算符和变量复用。结果提供最佳参考解对的下标、匹配片段数、覆盖率及解析状态。没有同语言有效参考解或只有简单模板时可返回证据不足。分值用于筛选需要核对题面、输入输出约束的候选；阈值校准说明见 [相似度校准](similarity-calibration.md)。

## 提交、成长与旧数据

`judging` 负责内存中的判题租约、终态、重判和作业截止计分。`progression` 根据去重的公开练习通过数生成 6 档用户等级，并提供独立的 8 档题目难度标签。调用方负责持久化提交并原子更新租约。

`uoj` 接收已解码的旧库提交行，保留来源编号、原始判定及未知值的诊断。旧库到 PostgreSQL 的快照导入、对账、重跑及激活流程见 [UOJ 历史迁移](uoj-import.md)。
