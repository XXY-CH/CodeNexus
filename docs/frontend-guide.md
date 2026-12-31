# CodeNexus V2 Web 前端说明

`prototype/` 使用 ES Modules 与 CSS Custom Properties。Compose 和发行包通过 Vite 生成带内容哈希的资源，浏览器加载本地 DOMPurify，在写入 Markdown 渲染缓存前净化输出。使用 Node 22.12+ 运行以下命令，再将 `CODENEXUS_WEB_STATIC_DIR` 指向 `dist/web`。

~~~sh
npm ci
npm run lint
npm test
npm run build
~~~

`scripts/dev_web.py`、Vite 开发态与 Vite 生产打包态均加载同一份本地 DOMPurify ESM（`prototype/vendor/purify.es.mjs`），保持开发与生产一致的 XSS 净化姿态，并由 `scripts/check_static_gates.py` 校对与 `node_modules/dompurify` 的字节一致性。ESLint 启用 `no-undef`、`no-unused-vars`、`eqeqeq` 等严格规则。浏览器验收使用 [Compose 整机流程](v2.0.0-refactor.md)。

## 目录结构

| 文件 | 职责 |
|---|---|
| `prototype/index.html` | 文档外壳、侧栏与顶栏框架、命令面板 `<dialog>`、快捷键帮助对话框与应用挂载点 |
| `prototype/assets/logo.svg` | `<CN>` 矢量标识（`currentColor` 自适应浅/深主题） |
| `prototype/tokens.css` | 同心圆角几何令牌（`R_outer = R_inner + padding`）、冷灰三层表面色阶、Chrome 109+ sRGB 默认色表与 `@supports (color: oklch(...))` 渐进增强 |
| `prototype/base.css` | 基础排版、焦点环、选区与减弱动效规则 |
| `prototype/styles.css` | 全部 15 个视图、首次登录改密对话框、v2 运维拓扑面板、独立居中登录页、可折叠侧栏与响应式适配样式 |
| `prototype/ide-editor.js` / `ide-editor.css` | 零依赖双层语法高亮代码编辑器（覆盖全部 9 种评测语言）、同步滚动行号槽、光标行高亮与编辑快捷键 |
| `prototype/data.js` | 纯领域枚举与格式化工具（8 档题目难度、6 档用户等级、7 档竞赛段位、判题耗时与状态映射、SVG 图标与安全 HTML 转义） |
| `prototype/i18n.js` | 原生中/英双语词典（`zh-CN` / `en`）、动态句式翻译与 DOM 树双向切换 |
| `prototype/markdown.js` | Markdown + LaTeX 数学渲染、有界 `O(1)` LRU 缓存与开发/生产一致的 DOMPurify 净化（`prototype/vendor/purify.es.mjs`） |
| `prototype/first-login.js` | 首次登录临时密码强制改密原生 `<dialog>` 流程（支持双语、密码显隐与内联错误恢复） |
| `prototype/diff.js` / `contest-replay.js` / `focus-trap.js` | 提交源码统一/并排 Diff、赛后动态榜单回放引擎与辅助焦点管理 |
| `prototype/views-public.js` | 首页、公开题库、分栏做题 IDE、公开评测流、训练营、公开练习/比赛双榜、个人主页、公开选手名片与登录/注册视图渲染 |
| `prototype/views-community.js` | 社区广场动态流、私信聊天、学习小组、消息通知与内容审核队列渲染 |
| `prototype/views-manage.js` | 竞赛列表、赛场、建赛、班级作业与名册、布置作业、教师出题/导入/查重、判题运维（含 v2 服务拓扑与 Outbox 状态）与核对抽屉渲染 |
| `prototype/api.js` | 同源 API 客户端、`probeBackend()` 探测、`ApiError` 错误映射（含可选服务 503 与配额 429）、幂等提交与 `pollSubmission` 状态轮询 |
| `prototype/problem-import.js` | 浏览器端多格式题目解析引擎（`.zip`、批量 `.in`/`.out`/`.ans`、FPS `.xml`、CodeNexus `.json`、Markdown、单点 16 MiB / 单题 128 MiB 校验与 10000 基点 Subtask 配平） |
| `prototype/app.js` | 状态管理、真实接口同步、可选服务降级感知与 SSE 连接退避、IDE 生命周期、命令面板与事件委托 |

## 启动方式

使用[源码 Compose](v2.0.0-refactor.md)可以同时启动网关、查分、试跑、判题和 PostgreSQL。调试未打包前端时，在[具备原生工具链和 cgroup 委派的 Linux 节点](native-judge.md)执行下列命令，开发脚本通过 Docker 创建临时 PostgreSQL。

```sh
docker pull postgres:16-alpine
cargo build --workspace --locked --release --bins
python3 scripts/dev_web.py --port 8080
```

访问 `http://127.0.0.1:8080`。启动时前端请求 `GET /v2/browser/bootstrap` 获取会话与可用入口，HTTPS 使用 `__Host-codenexus_session`，本地 HTTP 开发模式使用 `codenexus_session`；若后端不可达，页面会显示连接错误与重试入口，不展示假数据。

## 出题与 IDE 时限

网页新建题目时默认选中“按语言调整”，教师可改为“所有语言使用基础时限”。草稿保存和 CodeNexus JSON 导入导出使用 `limits.time_policy`。旧草稿、缺少策略的导入题包按统一时限处理。发布后改变策略需新建版本。

IDE 切换语言时从当前题目版本的 `language_time_ms` 读取预算，缺少该字段时回退到 `limits.time_ms`。试跑和逐点明细优先显示 `judged_cpu_time_us` 转换后的毫秒值，旧数据可显示墙钟或 Worker 耗时。`scripts/verify_ide.py` 在 Chromium 和 WebKit 逐语言核对显示值、试跑和正式提交。[标定表](native-judge.md)

## 视觉规范与旧版浏览器兼容

- **同心圆角结构（圆角包圆角）**：外层画布（`--color-canvas`）内嵌 `20px` 圆角工作区（`.main-col`）；数据表格、面板、统计条、IDE 左右工作区与浮层均采用外层柔和底托（`18px` / `16px` / `14px`）包裹内层卡片（`12px` / `10px` / `8px`），严格满足外圆角 = 内圆角 + 内边距。
- **跨平台排版**：统一使用系统无衬线字体栈（macOS / Windows / Linux 均清晰对齐）搭配等宽字体（`Maple Mono NF CN` 优先，回退系统等宽），无外链字体请求，完全符合 `font-src 'self'` CSP。
- **Chrome 109+ 与非 HTTPS 局域网兼容**：
  - `tokens.css` 与 `ide-editor.css` 全部颜色变量默认使用 sRGB `#hex` / `rgba(...)`，`oklch(...)` 仅放于 `@supports (color: oklch(0% 0 0))` 渐进增强块中；
  - 所有 CSS 均为标准平面选择器（不使用 Chrome 112+ 原生嵌套、不使用 `@scope`、不依赖 `:has()` 或 `color-mix()`）；`dvh` 前置 `vh` 回退、`1lh` 前置 `1.5em` 回退；
  - `api.js` 的 `createRequestId()` 在非 HTTPS 局域网 IP 下自动由 `crypto.randomUUID()` 回退至 `crypto.getRandomValues` RFC 4122 v4 / `Math.random()`；
  - 复制功能在 `navigator.clipboard` 不可用时自动回退至离屏 `<textarea>` + `document.execCommand("copy")`。

## 页面与后端接口覆盖

前端 15 个视图完整覆盖 [HTTP 接入指南](backend-api.md)、[排行榜](rankings.md)、[多题作业](multi-assignments.md)、[相似题接口](similarity-api.md)、[判题配置与校正重判](judge-admin-api.md) 与 [v2.0.0 重构验收](v2.0.0-refactor.md)：

| 路由 | 主要能力 |
|---|---|
| `#view=home` | 公开题库速览、近期竞赛、最近提交、教师任课班级、个人成长进度、公开榜 Top 5 与 8 档难度直达 |
| `#view=auth` | 居中登录与学生注册表单，支持受限访客门户与首次登录临时密码强制改密弹窗 |
| `#view=problems` / `#view=submissions` | 公开题库（8 档难度/标签/进度筛选、游标翻页、收藏与薄弱项推荐）与全站脱敏公开评测流 |
| `#view=tracks` | 官方与教师自定义阶段式训练营，按关卡顺序解锁并实时追踪进度 |
| `#view=ide` | 左右/上下可拖拽分栏做题工作区（支持专注模式、快速切题、双击复位与比例持久化）：9 语言高亮、云端草稿与自定义模板、样例批量试跑与自定义 `stdin`、幂等交题与 SSE 查分、逐点耗时（优先 `judged_cpu_time_us`）与编译诊断 |
| `#view=profile` / `#view=user` | 公开练习积分与 6 档等级、长期成长档案、错题本、代码模板、个人题单、UOJ 历史提交、受限 API 密钥、账号安全及公开选手名片 |
| `#view=community` | 动态广场、站内私信、学习小组、消息通知、内容审核与用户级 SSE 实时同步（社区服务停用时降级提示且不影响核心做题） |
| `#view=leaderboard` | 双页签全站榜单：「公开练习榜」（按 8 档题目难度加分排名）与「比赛 Ranking」（独立 Elo Rating 总榜与 7 档赛场段位），共享展示昵称设置/隐藏与游标翻页 |
| `#view=contests` / `#view=contest-room` | 竞赛列表与翻页、报名/组队、赛题、ACM/IOI/OI 榜单、赛后回放、Hack、申诉、组织者解榜与虚拟参赛 |
| `#view=classroom` | 班级与单题/多题作业切换、草稿发布、跨班克隆、批量订正/延期、提交汇总与按人核分、CSV 导出、源码批注抽屉、错因聚类与讲评教案、校级学年名册管理 |
| `#view=create-assignment` / `#view=create-contest` | 教师新建单题/多题作业（含实时标签分布预览）与新建 ACM/IOI/OI 赛事（支持公开或班级/邀请名单受限资格） |
| `#view=create-problem` | 我的题目与版本管理、草稿与自定义 Checker/Interactor/文件 I/O/提交答案配置、多格式与 ZIP 导入、参考解维护与结构查重 |
| `#view=ops` | 健康探针（`/healthz`）、多语言队列监控、v2 可选服务拓扑与判题事件 Outbox 状态、提交故障诊断、单条/批量重判、全站公告、站点策略、账号管理与合规审计导出 |
