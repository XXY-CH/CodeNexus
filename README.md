# CodeNexus V2 内核

CodeNexus V2 Core 提供 Rust 领域库、PostgreSQL 初始化工具、判题 Worker 和面向公开刷题的 HTTP 服务。后端开发可从[本地启动与验收](docs/backend-integration.md#本地启动与验收)跑通注册、交题和判分，再按[内核接口](docs/backend-integration.md#可调用入口)接入课堂、比赛、IDE 和管理功能。

首个后端 PR 的路由、Gemini 原型页面与 API 的对应关系、后续依赖和验收条件见[后端构建计划](docs/backend-build-plan.md)。

Gemini 接前端时，以[浏览器 API](docs/backend-api.md)和 [OpenAPI 3.1](docs/openapi.yaml) 为准；补后端路由时查 [Rust Core API](docs/core-api.md)。安装[启动指南](docs/backend-integration.md#本地启动与验收)中的 PostgreSQL 和 Python 镜像，执行 `cargo build --locked --release --bins`、`python3 scripts/dev_web.py`，再打开 `http://127.0.0.1:8080`。此联调环境自带题目 `plus-one`（版本 `v1`）和 Python Worker，Ctrl+C 后删除临时数据。使用 `--port` 可选择其他端口。端到端 API 流程可用 `python3 scripts/verify_web.py` 复验。

## Web 前端与多格式导题

`prototype/` 已完整接入同源 `codenexus-web` 全部 V2 HTTP 接口（自动探测 `/v2/browser/bootstrap` 在真实后端与离线静态预览间无缝切换），覆盖首页、独立居中登录页、公开题库、双层语法高亮与同步行号 IDE（含隔离样例试跑与实时判题轮询）、个人题单与 UOJ 历史、不含教师学习者排行榜、ACM/IOI 竞赛与受邀确认、班级多题作业/CSV/AI 教学分析与校级名册管理、参考解结构查重、判题运维重判，以及教师端 `.zip`（Hydro/UOJ/NOI）/ 批量 `.in+.out` / FPS `.xml` / JSON / Markdown 多格式快捷导入。样式与脚本已完成 Chrome 109+ 与非 HTTPS 局域网兼容。详见[Web 前端与导题说明](docs/frontend-guide.md)。

学生可通过 HTTP 登录、筛选公开题库、阅读题面、交题、查分和翻看个人记录。接口参数、复跑命令和各项 100 倍目标的实测进度见[公开刷题验收](docs/practice-acceptance.md)。

## 提交状态与容量

对初始化好的数据库设置 `CODENEXUS_DATABASE_URL`，运行 `cargo run --release --locked --bin codenexus-status`。默认监听 `127.0.0.1:8081`。使用 `GET /v2/submissions/{id}/status` 并提供 `Authorization: Bearer <session-token>`。服务按当前会话和提交所有者查库，成功时返回状态与分数；无效会话返回 401，找不到本人提交返回 404，队列满或数据库暂不可用返回 503。健康探针 `/healthz` 仅检查进程可响应。面向外部使用时，TLS 由入口代理提供。

多名学生同时轮询时，`PollDispatcher` 用有界队列将独立请求合并为一次批量查询。默认查分服务使用 4 个数据库连接、最多 256 条一批、40,000 个请求队列槽位，另有连接和在途字节限制。对已验证并构造好的公开练习交题，可通过 `Store::enqueue_public_batch` 一次原子写入最多 300 份；课堂、比赛及单份提交仍用各自原有入口。

实测条件与验收范围见[HTTP 连接压测](docs/status-http-benchmark.md)、[内核性能对照](docs/performance.md)和[用户场景缺口](docs/oj-scenario-audit.md)。

课堂集中交题、比赛刷榜和 3 万连接同时查分的时延见[混合负载验收](docs/mixed-load.md)。

`codenexus-core` 是服务端可直接调用的 Rust 库。用 `cargo test --locked` 验证领域规则、Python/C++ 解析器和模型适配器的本地 HTTP 通信。

## 年级、分班与任课老师

登录仅接受已启用的学生或老师账号。可信配置端调用 `Store::create_account` 建立账号。登录调用 `open_session` 校验 Argon2id 密码并签发有效期 12 小时的令牌。数据库仅保存令牌摘要；接入服务每次请求用 `session_principal` 得到当前身份，通过 `close_session` 注销。禁用账号或重设密码会撤销所有旧会话。

管理员属于教师。账号库里的 `admin` 和 `teacher` 均登录为 `Role::Teacher`。可信配置端通过 `Store::set_school_admins` 保存本校管理员名单。管理端调用 `initialize_roster`、`regroup_roster`、`promote_roster` 创建数据库名册、重新分班和升年级，事务内核验学校授权、账号角色和启用状态。撤权后再次操作时会使用更新后的名单。教师报告始终按所选学年的任课关系读取。

学校按学年和年级发布学生、班级与老师的名册。学年使用起始年份（如 2026 表示 2026–2027 学年）。高一可设 1、2、…、14 等数字班；高一升高二时按完整分班名单把每名学生分到一个选考班（A1、A2…）或学考班（B1、B2…）。新名单同时指定各班的任课老师，一位老师可教多个班，一个班可有多位老师。

例如高一 1 班的甲、乙，下一学年可以分别进入 A1 和 B1，来自 2 班的丙也可加入 A1。高二升高三默认沿用 A/B 班号，新学年的任课老师单独指定。历史查询使用对应学年的名册。写入作业提交时使用名册返回的 `class_id`；教师查询报告时使用 `assignment::teacher_classroom_report` 校验该学年的任课关系。名册按学年持久保存，数据库重连后可重新加载。

## IDE 与提交结果

服务层用 `Store::prepare_scoped_sample` 按身份、场景和题目版本选择公开样例。在有 Docker 权限的工作线程调用 `PreparedSample::execute`，用 `save_sample_result` 保存反馈。本人可凭试跑编号通过 `sample_result` 读取期望输出、实际输出、编译诊断及首个不同行。每项预览最多 4 KiB，行号按完整输出计算。

正式提交固定源码、语言、题目版本和接收时间。公开练习、课堂作业与比赛使用持久队列。`Store::status` 返回本人的状态与分数，`own_compilation_diagnostic` 返回当前判题尝试的编译诊断。浏览器草稿保留、改码重试和切换结果视图由后端和前端联调验收。

## 本地 Python 与 C++ 判题

运行环境需要 PostgreSQL、Docker daemon 和本机已拉取的可信 Python 3.12 Alpine 镜像。服务端以 `Store::init` 建表，以 `Store::publish` 固定题号、版本和测试数据，再把 `ide::submit` 返回的正式提交传给 `Store::enqueue`。数据库用一个事务保存提交和任务。题目版本一经发布即不可更换用例。Worker 按题目版本为每个执行用例设置时间和内存限制，默认值为 2 秒和 128 MiB。

向 Worker 提供本地 PostgreSQL 的 `CODENEXUS_DATABASE_URL` 和可信的 `CODENEXUS_PYTHON_IMAGE`（可指定已拉取的镜像摘要）。运行 `cargo run --locked --bin codenexus-worker` 持续领取任务；附加 `-- --once` 最多处理一份提交，`-- --drain` 处理当前可领取的任务后退出。环境变量 `CODENEXUS_WORKER_CONCURRENCY` 指定并发数（1–64，默认 1）；持续运行和 drain 模式下每路使用独立数据库连接，同一提交内的用例顺序执行。Worker 需要操作 Docker daemon 的权限，学生代码则在无网络、无宿主挂载、非 root、限制内存和输出的独立 Linux 容器中执行。预期答案在 Worker 侧比较。数据库连接当前使用本地明文传输。

C++ 使用 GNU C++17。数据库初次初始化或升级到语言配置版本后默认只接受 Python。部署具备 GCC 镜像的 Worker 后，运行 `codenexus-init --enable-cpp` 为目标数据库开放 C++ 提交。Worker 的 `CODENEXUS_CPP_IMAGE` 须为已拉取 GCC 镜像的完整摘要引用或本地镜像 ID。只配置 Python 的 Worker 只领取 Python 任务。成功编译的程序供同一任务的各用例复用，每个用例以独立容器运行。启用与停用流程见[后端集成](docs/backend-integration.md)。C++ 验收使用同样的数据库和镜像变量，执行 `cargo test --locked --test cpp_runtime -- --ignored`。

要复现集成验收，准备一个独立的空测试库，通过 `CODENEXUS_TEST_DATABASE_URL` 指向它，配置上述镜像变量，然后运行：

```sh
cargo test --locked --test python_runtime python_runtime_postgres_docker -- --ignored --exact
```

用例通过真实登录和内核交题入口发布并提交一道求和题，启动独立 Worker，再核对终态、归属和计数；同时覆盖任务竞争、租约失效和重复回报。验收数据保留在指定测试库中。

## 班级作业判题和成绩单

任课老师用 `Store::publish_roster_assignment` 按学校、年级、学年和班号从持久名册发布作业，同时保存截止时间和当学年的师生名册快照。学生通过 `Store::enqueue_assignment` 提交，服务端校验作者、班级成员身份、作业和题目版本。公开练习与作业共用判题队列，各自核算成绩。

任课老师通过 `Store::assignment_report` 获取全班成绩，包括未交、待判、系统错误，以及按时和迟交两组中的最佳有效提交。以服务端收件时间判定截止，恰好在截止时收到也算按时。重新连接数据库后仍可查询。成绩报告使用发布时的名册，后续分班不改变历史作业的归属。

在另一独立空测试库中运行 `cargo test --locked --test classroom_runtime classroom_runtime_postgres_docker -- --ignored --exact`，可验证从发布、并发交题到 Worker 判分和教师查分的流程。

## ACM 比赛

老师通过 `Store::publish_contest` 发布起止时间、可选封榜时间及固定题目版本。学生通过 `register_contest` 报名；`enqueue_contest` 按数据库收件时间区分赛时提交与赛后补题。比赛提交复用持久判题队列，单独计分。

`contest_scoreboard` 供组织老师和已报名学生查询。按解题数降序、总罚时升序排名，同分并列。每题只取首次通过，罚时为开赛至该次收件的整分钟数加此前每次有效失败的 20 分钟；系统异常和待判不计入罚时。冻结期间，学生榜只统计封榜前收到的提交，老师可查全榜。比赛结束后由组织老师调用 `unfreeze_contest` 解榜。补题保留提交结果，不改正式排名。

比赛集成验收使用独立空 PostgreSQL 数据库和本地 Python 镜像，运行 `cargo test --locked --test contest_runtime -- --ignored`。吞吐对照工具见 `scripts/bench_worker.py --help`。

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

`similarity::compare_problems` 接受两道题各自的一组参考解，使用 Tree-sitter 解析同语言的 Python 或 C++ 代码，比较有序语句片段、运算符和变量复用。结果提供最佳参考解对的下标、匹配片段数、覆盖率及解析状态。没有同语言有效参考解或只有简单模板时可返回证据不足。分值用于筛选需要核对题面、输入输出约束的候选；阈值尚未用真实题库标注集校准。

## 提交和旧数据

`judging` 负责内存中的判题租约、终态、重判和作业截止计分。`progression` 根据去重的公开练习通过数生成用户等级，并提供独立的题目难度标签。调用方负责持久化提交并原子更新租约。

`uoj` 接收已解码的旧库提交行，保留来源编号、原始判定及未知值的诊断。随库的明文判定解码器适用于合成样本。实际 UOJ 文件、SQL 导入以及比赛对账属于迁移工具的职责。

## UOJ 历史迁移

旧库到 PostgreSQL 的快照导入、对账、重跑及未映射数据的处理见[迁移文档](docs/uoj-import.md)。可按显式清单激活在线账号，以及有题包的公开练习题版本。历史成绩保留来源。显式核实为个人公开练习 AC 后，可按在线题号去重计入等级。
