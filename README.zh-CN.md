<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/logo-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/logo-light.svg">
  <img src="docs/assets/logo-light.svg" alt="CodeNexus" width="84" height="84">
</picture>

# CodeNexus

面向自主刷题、学校班级教学与编程竞赛的开源在线评测平台（Online Judge）。

[English](README.md) · **简体中文**

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshots/zh/ide-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/screenshots/zh/ide-light.png">
  <img src="docs/assets/screenshots/zh/ide-light.png" alt="CodeNexus 分栏代码 IDE" width="100%">
</picture>

</div>

---

## 概览

CodeNexus V2 由 Rust 领域内核、PostgreSQL 16 持久层、无网络非 root 的 9 语言 Docker 判题与试跑沙箱（Python 3 / C11 / C++17 / C++20 / Java 21 / Rust / Go / Node.js / PyPy 3）、合批查分与同源网关，以及 Vite 构建的 Web 前端组成；前端原生支持**中/英双语切换（`zh-CN` / `en`）**与浅/深双主题。

适用课堂规模的题包，每版最多 256 个测试点，每个输入或答案最多 1 MiB，合计最多 16 MiB。ZIP 解压总量 16 MiB 含配置文件。

### 核心能力

- **题库检索、训练营路径与知识掌握图谱**：原子分配 `P/B/T/U` 标准题号并支持前缀/数字统一检索，展示公开题通过率（`AC / 总提交`）；按 8 档难度分级加分（首次公开 AC 计 `+1` 至 `+35` 分），提供标签筛选、收藏、个人题单、官方与教师自定义**阶段式训练营**（`#view=tracks`，支持顺序闯关解锁与个人进度统计）、自动错题本与 `1d/3d/7d/14d` 间隔复习计划、个人知识点掌握度 SVG 雷达图与分档掌握条、6 档成长等级、近 26 周练习热力图、公开选手主页（`#view=user&id=...`）与独立公开练习榜（自动排除教师与教务账号，支持展示昵称与隐藏上榜）。
- **可拖拽分栏 IDE、文件输入输出与隔离自测**：高信息密度工作台，支持左右/上下可调分栏布局、快速切题抽屉、专注模式、全局快捷键与零依赖双层语法高亮（9 种语言）、同步行号槽、跨设备云端代码草稿（2 秒防抖自动同步与本地离线缓冲）、按语言自定义代码模板与默认起手模板、提交记录版本 Diff（统一/并排视图）、本地代码导入/下载、洁净题面打印（`@media print`）与 `⌘↵` 提交；通过独立 `codenexus-samples` 容器支持一键批量跑样例与自定义 `stdin` 自测，支持指定文件名输入输出（`<name>.in` / `<name>.out`）、提交答案题（`answer_only`）、Subtask 依赖图（`depends_on` DAG）与逐点明细（含 `跳过` 状态、分阶段耗时与内存指标）及编译诊断；内置 Markdown + LaTeX 渲染器、打包版 DOMPurify 净化与有界 `O(1)` LRU 缓存。
- **ACM / IOI / OI 竞赛、团队赛、自动解榜与独立 Elo 排名**：锁定赛题版本，支持多人团队赛（每队 1–5 人、邀请码组队、开赛锁名单与按队聚合榜单/罚时）、OI 赛制（赛中隐藏实时评测结果与榜单，赛后统一公布并按最后一次提交计分）、自动化赛事生命周期调度（到点自动解榜 `auto_unfreeze`）、无重绘 1 秒实时倒计时、居中对齐的 `A / B / C` 逐题矩阵榜单（含一血 `★` 高亮）、防公式注入 CSV 榜单导出、赛后榜单动态回放（时间轴滑块、多倍速播放与排名跃迁标记）、沙箱 Hack 反例校验与一键全赛场 System Test 补测、赛后成绩申诉与裁判仲裁重判、已结束比赛的个人虚拟参赛模式（独立倒计时与模拟名次，严格隔离正式榜与 Elo）、封榜冻结与组织者解榜、赛中公告答疑、按赛事隔离的「我的提交」、赛中自动隐藏逐点详情/提示/讨论，并仅对已结束且解榜的正式个人赛独立结算 Elo Rating。
- **校级治理、关闭自注册、班级教学与两两查重**：支持冷启动 CLI（`codenexus-init`）与运维中心账号建号（单人建号自动生成随机密码、`.csv`/`.txt` 批量导入学生与教师账号、一键导出带 UTF-8 BOM 防乱码的 Excel 凭证 CSV 与复制 TSV 便于下发）、实时关闭学生自注册（`403 registration_disabled`）及极简访客门户模式（未登录访问私有接口返回 `401 authentication_required`）；按学年与年级管理校级名册（高一初始化、高一→高二 A/B 分班重组、高二→高三升年级）；主从分栏式单题与多题作业工作台，支持**跨班克隆作业**、核分矩阵**多选学生批量要求订正与批量个别延期**、作业订正复核闭环、逐行教师代码批注、不可篡改成绩申诉与改分审计、按班分层教学（基础/标准/提高）、CSV 成绩导出、侧滑源码核对抽屉、标签通过统计，以及基于 Tree-sitter AST 的课堂作业与赛题学生代码两两查重与并排源码对比。
- **教师出题、测试点 ZIP、插图托管与合规运维**：多版本题目草稿与公开发布/定时公开/私有权限控制，支持标准文本比对、Python Checker、交互题 Interactor 与提交答案题，内置指定文件名 I/O 配置与可视化 Subtask DAG 编辑器；零外部依赖纯 Rust 测试点 `.zip` 批量导入/导出（`GET/POST /v2/teacher/problems/{id}/testdata.zip`）；基于魔数校验的题目插图上传托管（`POST /v2/teacher/media`，仅允许 PNG/JPEG/GIF/WEBP，`nosniff` + `default-src 'none'`，阻断 SVG/HTML）；纯前端导入 Hydro/UOJ `.zip`、FPS `.xml`、CodeNexus `.json`、Markdown 及 `.in/.out/.ans` 配对；Tree-sitter 参考解 AST 结构查重；支持自助改密、站级运维账号管理、全站公告横幅、**合规审计日志一键导出**（`GET /v2/ops/audit-export` 支持 CSV/JSON）、**PostgreSQL 定时逻辑备份与校验恢复脚本**（`scripts/backup_postgres.sh` / `scripts/restore_postgres.sh`）、实时队列健康条、提交诊断与单条/批量重判。
- **现代化社区、SSE 实时推送、受限 API 密钥与可选辅助**：现代化社区动态流，内置用户级 Server-Sent Events（`GET /v2/events/stream`）实时推送未读通知、私信与公告徽标；统一消息中心与防骚扰站内私信、班级与年级范围公告、邀请码学习小组（共享题单与小组打卡排行）、用户关注与仅聚合公开信号的动态流、讨论举报与内容审核队列、脱敏全站公开评测记录（严格过滤源码、作业与赛中提交）、题目讨论与 AC 门槛题解；最小权限 `cn_ak_...` 受限 API 密钥与调用审计日志、官方 MCP Server（`mcp/codenexus-mcp`），以及默认克制、可按需开启的辅助能力（赛中禁用的 L1–L3 思路提示、默认折叠的辅助起草、班级教学参考）。
- **智能讲评、错因聚类与长期成长档案**：面向课堂作业与赛题自动聚类学生高频错因（按首个失败测试点/子任务、判定类型、规范化编译错误签名与 Tree-sitter AST 结构相似度分组，并脱敏展示典型片段），一键生成结构化 Markdown 讲评教案（确定性模板保底 + 可选 AI 润色，支持复制、下载 `.md` 与打印）；结合知识点掌握度、自动错题本与题库通过率提供可解释的下一题薄弱项推荐；支持同知识点变式题举一反三（题库匹配 + 教师端可选 AI 一键生成未发布变式草稿）；提供严格分级隐私保护的学生长期编程成长档案（月度刷题与 Elo 双轨 SVG 趋势图、一次 AC 率、语言分布、优势/待强化知识点、仅本人及任课教师可见的课堂履约统计与打印/导出 PDF）。
- **判题容器加固、缓存与环境兼容**：全局公平 Docker 并行容器槽位池（`CODENEXUS_DOCKER_MAX_CONCURRENT`）、统一容器标签（`codenexus.managed=judge`）与启动及每 60 秒后台残留容器自动回收、Docker daemon 瞬时故障自动退避重试与双次强制清理；热点读接口内置并发有界 `RwLock` TTL 缓存，赛事榜单采用 `StandingsCache`，查分轮询由 `PollDispatcher` 合批，静态 `.js`/`.css` 启用 `Cache-Control`；前端兼容 Chrome 109+ 及非 HTTPS 校园局域网。

---

## 界面预览

以下截图均在本地 5 服务真实 Docker 栈上以桌面全尺寸（`1440×900` @2x Retina）直接采集，点击可查看原图。

### 分栏代码 IDE（浅色 / 深色）

支持题面与代码区、评测抽屉自由拖拽比例，缓存化渲染 Markdown 与数学公式，真实沙箱输出样例与自定义输入的耗时、内存与差异对比。

| 浅色主题 | 深色主题 |
| :---: | :---: |
| ![IDE 浅色模式](docs/assets/screenshots/zh/ide-light.png) | ![IDE 深色模式](docs/assets/screenshots/zh/ide-dark.png) |

### 公开题库与全站评测记录

支持 `P/B/T/U` 题号统一检索、难度/标签/进度筛选、`⌘K` 快速跳转与脱敏公开评测流。

![公开题库](docs/assets/screenshots/zh/problems.png)

![公开评测记录](docs/assets/screenshots/zh/submissions.png)

### 竞赛矩阵榜单与双轨排行榜

赛中实时倒计时、ACM/IOI `A / B / C` 逐题矩阵、赛中公告答疑，以及公开练习积分榜与比赛 Elo 榜单完全分离结算。

![竞赛榜单](docs/assets/screenshots/zh/contest-scoreboard.png)

![练习榜与比赛榜](docs/assets/screenshots/zh/leaderboard.png)

### 班级作业核分与判题运维

多题作业按人核分与 CSV 导出、校级学年分班升学、实时 Python/C++ 判题队列健康监控与逐点提交诊断。

![班级作业核分](docs/assets/screenshots/zh/classroom.png)

![判题运维中心](docs/assets/screenshots/zh/ops.png)

---

## 系统架构

| 组件 | 路径 / 二进制 | 职责 |
| --- | --- | --- |
| Web 前端 | `prototype/` | Vite 打包的同源单页应用（15 个视图，含训练营与极简访客门户），原生 `zh-CN` / `en` 国际化、浅/深双主题、SSE 实时同步与 Markdown+LaTeX LRU 缓存 |
| 同源网关 | `codenexus-web` | 托管静态资源（含 `Cache-Control`）、同源 Cookie 会话、站点策略门禁、Origin 校验、竞赛自动解榜定时器、SSE 实时流及教学/竞赛/训练营/插图/社区/运维路由，反代查分服务 |
| 查分与认证服务 | `codenexus-status` | Hyper 服务，承接认证、带并发读缓存的公开题库、合批轮询（`PollDispatcher`）与公开交题 |
| 判题 Worker | `codenexus-worker` | 基于 PostgreSQL 租约队列领取任务，在带并发槽位池与自动回收的无网络非 root Docker 容器中评测 9 种语言、文件 I/O、提交答案与 Subtask DAG |
| 样例与自测服务 | `codenexus-samples` | 独立隔离容器执行器，承接 IDE 公开样例批量试跑（含文件 I/O）与自定义 `stdin` 自测（`/v2/sample-runs`），共用容器槽位池与回收器 |
| 可选分析服务 | `codenexus-analysis` | 学生代码查重、参考解相似度比较 |
| 可选 AI 服务 | `codenexus-ai` | 模型调用、服务端密钥和并发控制 |
| 可选社区服务 | `codenexus-community`（`crates/community`） | 独立二进制与独立逻辑库（`codenexus_community`，支持 `--migrate`），唯一写入 9 张社区表并消费 Redis Streams 通知与投影 |
| 可选学习服务 | `codenexus-learning`（`crates/learning`） | 独立二进制与独立逻辑库（`codenexus_learning`，支持 `--migrate`），唯一写入 5 张学习表并消费 Redis Streams 判题与核心投影 |
| 可选教学服务 | `codenexus-teaching`（`crates/teaching`） | 独立二进制与独立逻辑库（`codenexus_teaching`，支持 `--migrate`），唯一写入 8 张教学表并经 Redis Streams 发布名册、作业与通知 |
| 事件中继与消息层 | `codenexus-events` + `crates/messaging` | 基于 Redis 7 Streams 的事务 Outbox 中继与消费组（5 条流）及多网关 fail-open 共享缓存（支持 `--status`、`--backfill`、`--prune`） |
| 数据库初始化 | `codenexus-init` | 事务化初始化与升级 PostgreSQL 16 schema（迁移 1–10，含 `--core-only` 四库隔离与单写入方角色授权），开关 9 种判题语言，冷启动建号与站点策略 |
| Rust 领域内核 | `src/`（`codenexus-core`）+ `crates/{contracts,judging}` | 核心 OJ 内核（零跨库 SQL、零依赖 Community/Learning/Teaching）、129 表唯一写入方清单、判题状态机、Subtask DAG、纯 Rust `.zip` 编解码、Elo 评级与 UOJ 迁移 |
| 官方 MCP Server | `mcp/codenexus-mcp/` | 基于受限 API 密钥（`cn_ak_...`）的 stdio Model Context Protocol 接入服务 |

---

## 快速开始

### 本地九语言 Compose

需要 Python 3、Docker Engine 和 Compose v2 或更新版本。首次在空目录配置时，准备脚本将七套工具链固定为当前 Docker daemon 的镜像 ID，并在仓库根目录生成权限为 0600 的 `.env`。复用已有数据库时先按[升级说明](docs/v2.0.0-refactor.md)保留凭据。

~~~sh
python3 scripts/prepare_compose.py
docker compose build init
docker compose up -d --no-build --wait
~~~

访问 `http://127.0.0.1:8080`。新库初始为空，包含独立样例服务。仅在专用空测试库运行 `python3 scripts/verify_compose.py`，它会创建题目和学生并验证九种语言。默认判题仍使用 Docker。独立 Linux 节点可试用 [Python / C11 / C++17 / C++20 标准输入输出的 nsjail 后端](docs/native-judge.md)。

### 1. 一键本地全栈联调

需要稳定版 Rust、Python 3、运行中的 Docker 以及以下基础镜像：

```sh
docker pull postgres:16-alpine
docker pull public.ecr.aws/docker/library/python:3.12-alpine
cargo build --workspace --locked --release --bins
python3 scripts/dev_web.py --port 8080
```

在浏览器打开 `http://127.0.0.1:8080`（可通过右上角 `EN / 中文` 按钮或 `?lang=en` 实时切换语言）。脚本会自动拉起临时 PostgreSQL 16、初始化 schema、预置示例公开题并启动全部核心服务；按 `Ctrl+C` 停止并清理临时数据。

### 2. 独立部署各服务进程

面向自建 PostgreSQL 16 部署时，配置 `CODENEXUS_DATABASE_URL` 并初始化 schema，再分别启动各服务（完整环境变量见 [HTTP 接入指南](docs/backend-api.md) 与 [后端集成说明](docs/backend-integration.md)）：

```sh
export CODENEXUS_DATABASE_URL="postgres://user:pass@127.0.0.1:5432/codenexus"
# 初始化 schema、开启所需语言、冷启动创建管理员并可选关闭学生自注册
target/release/codenexus-init --enable-cpp --enable-cpp20 \
  --create-account admin:teacher:ChangeMe123! \
  --grant-site-operator admin
target/release/codenexus-status

CODENEXUS_ALLOW_INSECURE_COOKIE=1 CODENEXUS_WEB_ORIGIN=http://127.0.0.1:8080 \
  target/release/codenexus-web

docker pull gcc:14
CODENEXUS_PYTHON_IMAGE=public.ecr.aws/docker/library/python:3.12-alpine \
CODENEXUS_CPP_IMAGE="$(docker image inspect --format '{{.Id}}' gcc:14)" \
CODENEXUS_WORKER_CONCURRENCY=4 \
CODENEXUS_DOCKER_MAX_CONCURRENT=16 \
  target/release/codenexus-worker
```

---

## 文档导航

- [v2.0.0 重构设计与验收](docs/v2.0.0-refactor.md)

- **Web 与接口** — [前端说明](docs/frontend-guide.md) · [HTTP 接入指南](docs/backend-api.md) · [OpenAPI 3.1](docs/openapi.yaml) · [MCP 与外部工具接入](docs/ai-integration.md) · [MCP Server 说明](mcp/codenexus-mcp/README.md)
- **领域规范** — [Core 内核文档](docs/core-overview.md) · [Core API 参考](docs/core-api.md) · [赛事规则](docs/contest-core.md) · [排行榜接口](docs/rankings.md) · [多题作业接口](docs/multi-assignments.md) · [Special Judge 与交互题](docs/special-judge.md) · [AST 查重接口](docs/similarity-api.md)
- **运维与验收** — [判题运维手册](docs/judge-operations.md) · [PostgreSQL 备份与恢复手册](docs/backup-and-recovery.md) · [判题配置与重判接口](docs/judge-admin-api.md) · [UOJ 历史迁移](docs/uoj-import.md) · [部署容量说明](docs/deployment-capacity.md) · [性能与压测验收](docs/practice-acceptance.md)

---

## 许可证

CodeNexus 原创代码采用 [Apache License 2.0](LICENSE)。第三方依赖和导入的题目等内容保留各自的授权条款。

## 测试与验收

```sh
# Rust 单元测试（领域规则、解析器、AST 查重、安全不变量）
cargo test --locked

# 静态与冒烟门禁（JS 语法、Safari 15.4 兼容、OpenAPI $ref、MCP stdio、README 链接）
python3 scripts/check_static_gates.py

# 端到端 Web HTTP 验收（需本地 PostgreSQL 与 Docker 镜像）
python3 scripts/verify_web.py
python3 scripts/verify_web_phase2.py
python3 scripts/verify_web_phase3.py
python3 scripts/verify_web_phase4.py
python3 scripts/verify_k1_k6.py
python3 scripts/verify_phase_a.py
python3 scripts/verify_phase_b.py
python3 scripts/verify_phase_c.py
python3 scripts/verify_phase_d.py
python3 scripts/verify_phase_e.py
python3 scripts/verify_contest_survival.py
python3 scripts/verify_cluster_mq.py
python3 scripts/verify_core.py
```

`.github/workflows/` 已配置自动化 GitHub Actions：每次 `push` / `pull_request` 自动运行静态门禁、`rustfmt`/`clippy`、单元测试、五语言专项套件及九语言 Compose 双浏览器验收（`ci.yml`），每周执行 RustSec 依赖漏洞审计（`security.yml`），版本标签与 Cargo 匹配且同一提交的 CI 通过后，打包、证明并发布双平台构建产物（`release.yml`）。
