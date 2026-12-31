# V2 内核验收范围

后端可依赖下列 Rust 接口。公开刷题另有 HTTP 验收。使用 [后端接入说明](backend-integration.md) 初始化数据库和 Worker，运行 `python3 scripts/verify_core.py` 可在独立数据库中复验功能。

| 需求 | 内核提供的用户流程 | 可复跑的验收 |
|---|---|---|
| R1 学校身份 | 学生自助注册；教师兼任获授权学校的管理员；高一数字班升入 A/B 班，按学年保存师生映射 | `session_storage`、`school_storage`、`classroom_reads` 覆盖两校、升学和历史作业 |
| R2 出题 | 作者草稿、版本、按语言或统一时限、公开样例、隐藏数据、限班及定时公开；比赛和课堂固定版本 | `problem_authoring` 验证其他教师无法绑定私题，学生读不到隐藏数据 |
| R3 判题和 IDE | 九语言 nsjail 试跑、预期与实际输出、编译诊断、正式交题、源码回访；支持传统题、子任务部分分、SPJ 和行协议交互题 | `ide_sample_runtime`、`python_runtime`、`cpp_runtime`、`subtask_runtime`、`special_judge`、`interactive_judge` 覆盖判题模式，`verify_compose.py` 核对九语言及实际 CPU 预算 |
| R4 教学 | 师生按本人查班级、作业和成绩；教师查看按时与补交最佳成绩、未交学生、授权源码、导出 CSV 和课堂分析 | `classroom_runtime`、`classroom_reads`；教学分析可只用聚合统计 |
| R5 恢复与运维 | 中断后重新领取、租约与旧结果隔离；授权运维教师可定位故障、按原编号重判 | `python_runtime`、`judge_operations` 检查重复重判和计分刷新 |
| R6 比赛 | 赛事目录、规则、报名窗口、选手读题、ACM 或 IOI 计分、封榜和解榜、赛后补题 | `contest_directory`、`contest_runtime` 验证并列、部分分、补题与观赛权限 |
| R7–R9 课外练习 | 游客找题，独立学生先答错再通过，按进度筛题，查看难度颜色、个人等级、收藏及题单 | `practice_http`、`public_catalog`、`collections`；HTTP 流程包括重新登录与查历史 |
| R10 改造版 UOJ | 原库归档、逐行对账、显式激活版本与账号、本人历史、经核实的公开 AC 去重计数 | `uoj_activation` 加载原 DDL 与合成数据，接入 MariaDB、PostgreSQL 及真实 Worker |

Web 前端（`prototype/`）现已完成全部 HTTP 接口接线、编辑器草稿保留、改码重试、视图切换与多格式导题，并在真实 PostgreSQL 与 `codenexus-web` 上通过无头浏览器端到端联调（详见 [Web 前端指南](frontend-guide.md)）。IDE 公开样例按版本执行文本比较、Checker 或交互器，正式 Worker 按有效评测版本处理隐藏用例。AI 适配器使用本地 HTTP 测试服务验收，真实模型服务和题目相似性阈值仍需实际供应商与标注题库验证。旧站切换仍需生产快照及题包对账。

## 部署与故障复验

- 空单库运行 `python3 scripts/verify_compose.py --single-db`，空四库集群使用 `--cluster`。两套用例均核对 Worker 与 Samples 的私有 cgroup、CPU 增量和实际判决。独立 Linux 节点用 `scripts/verify_native.py` 验证超限、编译诊断及请求截止。
- `scripts/verify_contest_survival.py` 覆盖五个可选服务逐个和同时停机。`scripts/verify_cluster_mq.py` 验证 Redis 重启、三域断库、事件幂等及四库备份和单域恢复。[部署和验收记录](v2.0.0-refactor.md)

## 升级与权限回归

| 后端需要保留的行为 | 验收入口 |
|---|---|
| 认证请求限速时返回 429；认证队列满时返回 503，同期交题仍能取得 202 和持久化任务。 | `python3 scripts/verify_auth_http.py`，也由完整的 `verify_core.py` 调用。 |
| 限定参赛使用学年名册或已启用的学生账号。升级前无法证实归属的明确邀请进入待确认，组织者核实后可恢复；已报名的学生在确认前仍受赛题和非公开榜单的权限检查。 | `python3 scripts/verify_core.py --only contest_eligibility`。升级前后数据用 `python3 scripts/verify_v2_upgrade.py` 核对。 |
| 旧版无作者私题需要按教师、题号和版本显式授权，撤权后既有课堂和比赛仍可读原绑定。按新版本批量校正后，重判保留旧结果。 | `python3 scripts/verify_core.py --only classroom_runtime`、`--only contest_runtime` 和 `--only judge_corrections`。 |

独立运行 HTTP 或升级脚本前，先执行 `cargo build --release --locked --bins`。镜像和数据库要求见[后端接入说明](backend-integration.md)。

并发验收另见[公开练习性能](practice-acceptance.md)和[查分容量](status-http-benchmark.md)。3 万连接的本人查分与全站混合业务容量是两项独立指标。全部非判题操作在 300 并发下提升 100 倍仍未实证。
