# CodeNexus V2

CodeNexus V2 是面向自主刷题、学校班级教学与编程竞赛的开源在线评测平台（Online Judge），包含零构建同源 Web 前端、Rust 同源网关与高并发查分服务、PostgreSQL 持久层、Docker 隔离判题与样例试跑执行器、Rust 领域内核，以及面向改造版 UOJ 的历史迁移工具。

## 核心能力

- **自主刷题与个人成长**：公开题库多维筛选（题号、标题、8 档难度、标签、进度）与游标翻页、题目收藏与个人题单管理、基于去重公开 AC 的 6 档用户等级、学习者公开练习排行榜（自动排除教师与教务账号，支持昵称偏好与隐藏）。
- **分栏代码 IDE 与隔离样例试跑**：内置零依赖双层语法高亮编辑器（Python 3 / C++20）、1:1 同步滚动行号槽与光标行指示、隔离公开样例试跑（输入/期望/实际三栏对比、首个差异行与编译诊断）、幂等交题轮询、测试点明细与历史源码回填。
- **班级教学与多题作业**：按学年与年级维护学校名册（支持高一数字班初始化、高一升 A/B 选考学考分班重组、高二升高三）、单题与多题作业草稿/发布、按服务端接收时间区分按时与补交、未交学生核对、CSV 导出、侧滑源码抽屉，以及按需触发的出题标签偏向与 AI 教学建议。
- **ACM 与 IOI 竞赛**：比赛目录与资格报名、固定题目版本、ACM 罚时与 IOI 部分分榜单、封榜冻结与组织者赛后解榜、赛后补题隔离、以及升级后待确认受邀学生核验。
- **教师出题、多格式导题与运维**：题目草稿与多版本发布、传统文本/Checker/交互题判题模式、纯前端多格式快捷导入（Hydro/UOJ/NOI `.zip` 题包、批量 `.in/.out/.ans` 拖拽配对、FPS `.xml` 多题导入、CodeNexus `.json` 导入导出、Markdown 题面识别）、Tree-sitter 参考解 AST 结构查重、以及判题故障排查、单条重判与按范围批量校正重判。
- **浏览器与机房环境兼容**：Web 前端全面适配 **Chrome 109+**（全量 sRGB `#hex`/`rgba` 基础令牌 + `oklch` 渐进增强、`vh`/`em` 回退）与**非 HTTPS 校园局域网 HTTP**（UUID 与剪贴板回退），并支持浅/深双主题切换。

## 系统架构

| 组件 | 路径 / 二进制 | 职责 |
|---|---|---|
| Web 前端 | `prototype/` | 零构建同源浏览器界面（12 个视图），自动探测 `/v2/browser/bootstrap` 在真实后端与离线演示间切换 |
| 同源网关 | `codenexus-web` | 提供 `prototype/` 静态页面、同源 Cookie 会话（`/v2/browser/*`）、Origin 校验、教学/竞赛/出题/排行/运维路由，并反代核心查分路由 |
| 查分与认证服务 | `codenexus-status` | Hyper 高并发 HTTP 服务，承接登录注册、公开题库、合批查分轮询（`PollDispatcher`）与公开交题 |
| 判题 Worker | `codenexus-worker` | 基于 PostgreSQL 租约队列领取任务，在无网络、非 root 的独立 Docker 容器中编译和评测 Python / C++ 提交 |
| 样例试跑服务 | `codenexus-samples` | 独立隔离执行器，专门处理 IDE 公开样例试跑（`/v2/sample-runs`），避免挤占正式判题队列 |
| 数据库初始化 | `codenexus-init` | 事务化初始化与升级 PostgreSQL 16 schema，以及开关 C++ 等判题语言配置 |
| Rust 领域内核 | `src/` (`codenexus-core`) | 承载名册、作业、判题状态机、成长等级、课堂聚合、Tree-sitter 查重、竞赛计分与 UOJ 解码的共享库 |

## 快速开始

### 1. 一键本地全栈联调（推荐）

需要稳定版 Rust、Python 3、运行中的 Docker 以及以下两个本地镜像：

```sh
docker pull postgres:16-alpine
docker pull public.ecr.aws/docker/library/python:3.12-alpine
cargo build --locked --release --bins
python3 scripts/dev_web.py --port 8080
```

随后在浏览器打开 `http://127.0.0.1:8080`。该脚本会自动拉起临时 PostgreSQL 16、初始化数据库、预置示例公开题 `plus-one`（`v1`）并启动 `codenexus-status`、`codenexus-web`、`codenexus-worker` 与 `codenexus-samples`；按 `Ctrl+C` 停止并清理临时数据。

### 2. 独立部署各服务进程

面向自建 PostgreSQL 16 数据库部署时，先设置 `CODENEXUS_DATABASE_URL` 并初始化 schema，再分别启动服务（完整环境变量见 [HTTP 接入指南](docs/backend-api.md) 与 [后端集成说明](docs/backend-integration.md)）：

```sh
export CODENEXUS_DATABASE_URL="postgres://user:pass@127.0.0.1:5432/codenexus"
target/release/codenexus-init
target/release/codenexus-status

# 同源网关（默认监听 127.0.0.1:8080，静态目录指向 prototype/）
CODENEXUS_WEB_ORIGIN=http://127.0.0.1:8080 \
  target/release/codenexus-web

# 判题 Worker（如需启用 C++，另运行 codenexus-init --enable-cpp 并配置 CODENEXUS_CPP_IMAGE）
CODENEXUS_PYTHON_IMAGE=public.ecr.aws/docker/library/python:3.12-alpine \
  target/release/codenexus-worker
```

### 3. 纯前端离线界面预览

无需数据库与后端，也可直接用静态服务预览全部前端页面与交互（自动进入离线演示模式）：

```sh
python3 -m http.server 4173 -d prototype
```

访问 `http://127.0.0.1:4173`。

## 文档导航

### Web 前端与交互
- [Web 前端与多格式导题说明](docs/frontend-guide.md) — 目录结构、12 个视图覆盖清单、Chrome 109+ / 内网兼容与 ZIP/FPS/JSON/Markdown 导入用法

### HTTP 接入与接口规范
- [HTTP 接入指南](docs/backend-api.md) — 同源会话 Cookie、公开刷题、试跑、收藏与题单、教师出题、名册、课堂、竞赛、教学分析与错误码
- [OpenAPI 3.1 规范](docs/openapi.yaml) — 机器可读的完整 HTTP 接口定义
- [排行榜接口](docs/rankings.md) — 公开练习榜与昵称偏好配置
- [多题作业接口](docs/multi-assignments.md) — 多题作业草稿、发布、补交规则与按题/按人汇总
- [相似题与参考解接口](docs/similarity-api.md) — 教师参考解管理与 AST 结构查重对比
- [判题配置与校正重判接口](docs/judge-admin-api.md) — Checker / 交互题配置与按范围批量校正重判

### Rust Core 内核
- [CodeNexus V2 Core 内核文档](docs/core-overview.md) — 领域模型、容器判题、课堂/赛事/分析/查重内核机制（同步作为 `codenexus-core` crate 根文档）
- [Rust Core API 参考](docs/core-api.md) — 公共类型与 `Store` 方法索引
- [后端集成说明](docs/backend-integration.md) — 直接嵌入 `codenexus-core` 与多语言 Worker 部署
- [赛事内核规则](docs/contest-core.md) — ACM 罚时、IOI 计分、封榜与受限资格细则
- [Special Judge 与交互题](docs/special-judge.md) — Checker 与行协议交互评测说明
- [相似度阈值校准](docs/similarity-calibration.md) — 结构相似度评估与校准工具说明

### 运维、迁移与验收
- [判题运维手册](docs/judge-operations.md) — 租约恢复、重判操作、题包上限与故障诊断
- [UOJ 历史数据迁移](docs/uoj-import.md) — 改造版 UOJ 快照导入、对账、重跑与账号/题目激活
- [后端构建与阶段进度](docs/backend-build-plan.md) — 分阶段交付记录与部署边界
- [部署容量与连接预算](docs/deployment-capacity.md) — PostgreSQL 连接、HTTP 套接字、超时和共享出口限流
- [用户场景验收范围](docs/oj-scenario-audit.md) — R1–R10 需求覆盖与回归入口
- [公开刷题性能验收](docs/practice-acceptance.md) · [混合负载验收](docs/mixed-load.md) · [内核性能对照](docs/performance.md) · [查分连接压测](docs/status-http-benchmark.md) · [网关容量说明](docs/web-capacity.md)

## 测试与验收

```sh
# Rust 领域规则、解析器与文档测试
cargo test --locked

# 端到端 Web HTTP 验收（需本地 PostgreSQL 与 Docker 镜像）
python3 scripts/verify_web.py
python3 scripts/verify_web_phase2.py
python3 scripts/verify_web_phase3.py
python3 scripts/verify_web_phase4.py

# 完整内核与专项验证
python3 scripts/verify_core.py
```
