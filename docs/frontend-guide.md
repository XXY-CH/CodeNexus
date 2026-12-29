# CodeNexus V2 Web 前端说明

`prototype/` 使用 ES Modules 与 CSS Custom Properties。Compose 和发行包通过 Vite 生成带内容哈希的资源，浏览器加载本地 DOMPurify，在写入 Markdown 渲染缓存前净化输出。使用 Node 22.12+ 运行以下命令，再将 `CODENEXUS_WEB_STATIC_DIR` 指向 `dist/web`。

~~~sh
npm ci
npm run lint
npm test
npm run build
~~~

`scripts/dev_web.py` 和源码开发模式可直接加载 `prototype/`，使用渲染器原有的转义及链接协议限制。DOMPurify 由 Vite 在打包时接入。浏览器验收使用 [Compose 整机流程](v2.0.0-refactor.md)。

## 目录结构

| 文件 | 职责 |
|---|---|
| `prototype/index.html` | 文档外壳、侧栏与顶栏框架、命令面板 `<dialog>` 与应用挂载点 |
| `prototype/assets/logo.svg` | `<CN>` 矢量标识（`currentColor` 自适应浅/深主题） |
| `prototype/tokens.css` | 同心圆角几何令牌（`R_outer = R_inner + padding`）、冷灰三层表面色阶、Chrome 109+ sRGB 默认色表与 `@supports (color: oklch(...))` 渐进增强 |
| `prototype/base.css` | 基础排版、焦点环、选区与减弱动效规则 |
| `prototype/styles.css` | 全部 12 个视图的圆角嵌套结构样式、独立居中登录页、可折叠侧栏与响应式适配 |
| `prototype/ide-editor.js` / `ide-editor.css` | 零依赖双层语法高亮代码编辑器（Python 3 / C++20）、同步滚动行号槽、光标行高亮与编辑快捷键 |
| `prototype/data.js` | 纯领域枚举与格式化工具（8 档题目难度、6 档用户等级、判题状态映射、SVG 图标与安全 HTML 转义） |
| `prototype/views-public.js` | 首页、公开题库、分栏做题 IDE、公开练习排行榜、个人主页与登录/注册视图渲染 |
| `prototype/views-manage.js` | 竞赛列表、赛场、建赛、班级作业与名册、布置作业、教师出题/导入/查重、判题运维与核对抽屉渲染 |
| `prototype/api.js` | 同源 API 客户端、`probeBackend()` 探测、`ApiError` 中文映射、幂等提交与 `pollSubmission` 状态轮询 |
| `prototype/problem-import.js` | 浏览器端多格式题目解析引擎（`.zip`、批量 `.in`/`.out`/`.ans`、FPS `.xml`、CodeNexus `.json`、Markdown、16 MiB 校验与 10000 基点 Subtask 配平） |
| `prototype/app.js` | 状态管理、真实接口同步、IDE 生命周期、命令面板与事件委托 |

## 启动方式

后端准备好 PostgreSQL 与 Docker 镜像后，构建并运行同源开发栈（`codenexus-web` 默认托管 `prototype/`）：

```sh
cargo build --locked --release --bins
python3 scripts/dev_web.py --port 8080
```

访问 `http://127.0.0.1:8080`。启动时前端请求 `GET /v2/browser/bootstrap` 获取会话与可用入口，使用 `__Host-` 会话 Cookie 完成登录、注册与注销；若后端不可达，页面会显示连接错误与重试入口，不展示假数据。

## 视觉规范与旧版浏览器兼容

- **同心圆角结构（圆角包圆角）**：外层画布（`--color-canvas`）内嵌 `20px` 圆角工作区（`.main-col`）；数据表格、面板、统计条、IDE 左右工作区与浮层均采用外层柔和底托（`18px` / `16px` / `14px`）包裹内层卡片（`12px` / `10px` / `8px`），严格满足外圆角 = 内圆角 + 内边距。
- **跨平台排版**：统一使用系统无衬线字体栈（macOS / Windows / Linux 均清晰对齐）搭配等宽字体（`Maple Mono NF CN` 优先，回退系统等宽），无外链字体请求，完全符合 `font-src 'self'` CSP。
- **Chrome 109+ 与非 HTTPS 局域网兼容**：
  - `tokens.css` 与 `ide-editor.css` 全部颜色变量默认使用 sRGB `#hex` / `rgba(...)`，`oklch(...)` 仅放于 `@supports (color: oklch(0% 0 0))` 渐进增强块中；
  - 所有 CSS 均为标准平面选择器（不使用 Chrome 112+ 原生嵌套、不使用 `@scope`、不依赖 `:has()` 或 `color-mix()`）；`dvh` 前置 `vh` 回退、`1lh` 前置 `1.5em` 回退；
  - `api.js` 的 `createRequestId()` 在非 HTTPS 局域网 IP 下自动由 `crypto.randomUUID()` 回退至 `crypto.getRandomValues` RFC 4122 v4 / `Math.random()`；
  - 复制功能在 `navigator.clipboard` 不可用时自动回退至离屏 `<textarea>` + `document.execCommand("copy")`。

## 页面与后端接口覆盖

前端 12 个视图完整覆盖 [HTTP 接入指南](backend-api.md)、[排行榜](rankings.md)、[多题作业](multi-assignments.md)、[相似题接口](similarity-api.md) 与 [判题配置与校正重判](judge-admin-api.md)：

| 路由 | 主要能力 |
|---|---|
| `#view=home` | 公开题库速览、近期竞赛、最近提交、教师任课班级、个人成长进度、公开榜 Top 5 与 8 档难度直达 |
| `#view=auth` | 居中登录与学生注册表单，注册成功后自动登录并开启公开练习榜单展示 |
| `#view=problems` | 公开题库：8 档难度速筛、关键词/标签/状态筛选、游标翻页与题目收藏 |
| `#view=ide` | 左右/上下可拖拽分栏做题工作区（支持双击复位、键盘微调与比例持久化）：侧栏在进入 IDE 时自动收起、离开时恢复；语法高亮、样例复制、隔离样例试跑（`POST /v2/sample-runs`）、幂等交题轮询、逐点评测详情与编译诊断 |
| `#view=profile` | 公开练习积分与 6 档等级、8 档难度积分分布、独立比赛 Rating 汇总与历史、收藏夹、个人题单管理、提交记录分页与 UOJ 历史提交查询 |
| `#view=leaderboard` | 双页签全站榜单：「公开练习榜」（按 8 档题目难度加分排名）与「比赛 Ranking」（独立 Elo Rating 总榜与 7 档赛场段位），共享展示昵称设置/隐藏与游标翻页 |
| `#view=contests` / `#view=contest-room` | 竞赛列表与翻页、报名、赛题、ACM/IOI 榜单、组织者解榜与受邀资格确认 |
| `#view=classroom` | 班级与单题/多题作业切换、草稿发布、提交汇总与按人核分、CSV 导出、源码与提交历史抽屉、标签分析与教学建议、校级学年名册管理 |
| `#view=create-assignment` / `#view=create-contest` | 教师新建单题/多题作业（含实时标签分布预览）与新建 ACM/IOI 赛事（支持公开或班级/邀请名单受限资格） |
| `#view=create-problem` | 我的题目与版本管理、草稿与自定义 Checker/Interactor 判题配置、多格式快捷导入、参考解维护与结构查重 |
| `#view=ops` | 健康探针（`/healthz`）、提交故障诊断、单条幂等重判与批量判题版本校正 |
