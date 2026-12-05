# CodeNexus V2 Web 前端与导题说明

`prototype/` 是与 `codenexus-web` 同源部署的零构建 Web 前端（原生 ES Modules + CSS Custom Properties），完整覆盖 CodeNexus V2 后端全部 HTTP 接口，并支持无后端离线演示回退。

## 目录结构

| 文件 | 职责 |
|---|---|
| `prototype/index.html` | 文档外壳、无闪烁浅/深主题初始化脚本、Fontshare `Satoshi` 加载与应用挂载点 |
| `prototype/assets/logo.svg` | 官方 `<CN>` 几何节点连字矢量标识（`currentColor` 自适应浅/深主题） |
| `prototype/tokens.css` | 统一冷调微灰（`hue 248–255`）浅/深双主题令牌、8 档题目难度色表、6 档用户等级色表、判题状态色表与本机 `@font-face`（`Anthropic Serif` / `Maple Mono NF CN`） |
| `prototype/base.css` | 基础排版、焦点环、选区与减弱动效规则 |
| `prototype/styles.css` | 全部 12 个视图的平面 `1px` 架构样式、独立无侧栏登录页、自由伸缩侧栏与响应式适配 |
| `prototype/ide-editor.js` / `ide-editor.css` | 零依赖双层语法高亮代码编辑器（Python 3 / C++20）、1:1 同步滚动行号槽、光标行高亮、`Tab`/`Shift+Tab`/`Enter`/`⌘↵` 编辑快捷键与状态条 |
| `prototype/api.js` | 同源 API 客户端（95 个零依赖导出）、`probeBackend()` 探测、`ApiError` 中文映射、幂等提交与 `pollSubmission` 状态轮询 |
| `prototype/problem-import.js` | 浏览器端多格式题目解析引擎（`.zip`、批量 `.in`/`.out`/`.ans`、FPS `.xml`、CodeNexus `.json`、Markdown、16 MiB 校验与 10000 基点 Subtask 配平） |
| `prototype/app.js` / `prototype/data.js` | 12 视图路由与交互状态机、在线 Live 模式与离线演示回退数据 |

## 启动方式

### 1. 同源连接真实后端（Live 模式）

后端准备好 PostgreSQL 与 Docker 镜像后，构建并运行同源开发栈（`codenexus-web` 默认提供 `prototype/`）：

```sh
cargo build --locked --release --bins
python3 scripts/dev_web.py --port 8080
```

打开 `http://127.0.0.1:8080`。启动时前端自动调用 `GET /v2/browser/bootstrap`：
- 返回 `200` 时进入 **Live 模式**：启用真实 `__Host-` 会话 Cookie 登录/注册/注销、隐藏演示角色切换器，所有读写均直连后端 API。
- 单独使用静态服务器打开（如 `python3 -m http.server 4173 -d prototype`）且 `/v2/browser/bootstrap` 返回 `404` 时，自动回退至 **离线演示模式**，左下角账号浮层提供四角色与四态切换预览。

## 设计体系与旧版 Chrome 兼容

- **视觉与排版**：统一冷调微灰内嵌画布（浅/深双主题）、低饱和深海钴蓝单一功能信号、全平面 `1px` 细线（无 3D 键帽或装饰卡片）；`Anthropic Serif` 用于主标题与题面阅读，`Satoshi` + 系统中文无衬线用于 UI 控件与字标，`Maple Mono NF CN` 用于代码、题号与等宽数值。
- **Chrome 109+ 与非 HTTPS 局域网兼容**：
  - `tokens.css` 与 `ide-editor.css` 全部颜色变量均以精确换算的 sRGB `#hex` / `rgba(...)` 作为默认声明，并将 `oklch(...)` 放于 `@supports (color: oklch(0% 0 0))` 渐进增强块中；
  - `base.css` 不含裸 `color-mix(...)`；`styles.css` 所有 `dvh` 均前置 `vh` 回退、`1lh` 前置 `1.5em` 回退；
  - `api.js` 的 `createRequestId()` 在非 HTTPS 局域网 IP 下自动由 `crypto.randomUUID()` 回退至 `crypto.getRandomValues` RFC 4122 v4 / `Math.random()`；
  - `ide-editor.js` 与 `app.js` 的复制功能在 `navigator.clipboard` 不可用时自动回退至离屏 `<textarea>` + `document.execCommand("copy")`。

## 页面与后端接口覆盖

前端全部 12 个视图覆盖 [HTTP 接入指南](backend-api.md)、[排行榜](rankings.md)、[多题作业](multi-assignments.md)、[相似题接口](similarity-api.md) 与 [判题配置与校正重判](judge-admin-api.md) 的全部功能接口：

| 路由 | 角色与主要能力 |
|---|---|
| `#view=home`（默认首页） | 角色感知首页：教师作业核分与快捷出题、学生待办作业、独立用户继续练习、近期 ACM/IOI 赛事进度、公开榜 Top 5 与 8 档难度直达 |
| `#view=auth` | 无侧栏独立居中登录 / 学生注册页，注册成功后自动登录并开启公开练习榜单展示 |
| `#view=problems` | 公开题库：8 档难度速筛条、标题/题号/标签/进度筛选、游标翻页（`加载更多`）与题目收藏 |
| `#view=ide` | 左右分栏做题工作区：自由收缩/展开侧栏（`⌘B`）、`Maple Mono` 语法高亮与同步行号、样例一键复制、隔离样例试跑（`POST /v2/sample-runs` 三栏对比与首次差异行 + `刷新结果`）、幂等交题轮询、测试点明细、编译诊断与历史源码载入编辑器 |
| `#view=profile` | 三标签：概览与收藏（6 档等级与 8 档分布）、我的题单（新建/改名/删除/增删题目）、UOJ 历史提交按实例分页查询 |
| `#view=leaderboard` | 学习者公开练习排行榜（严格不含教师）：6 档速筛、昵称展示/隐藏偏好、难度构成条、右侧实时选手速览与全站等级分布阶梯 |
| `#view=contests` / `#view=contest-room` | 竞赛列表、报名、比赛题目、ACM/IOI 榜单（封榜 `?` 与组织者解榜 `POST /unfreeze`）、赛时/补题提交与组织者受邀确认（`/invitations`） |
| `#view=classroom` | 学年/班级/作业切换（兼容单题作业与多题作业）、按人核分表（截止/补交/未交）、CSV 导出、侧滑源码与该生完整作业提交历史抽屉、标签偏向与按需触发 AI 教学建议（`POST /analysis`）、以及校级学年名册初始化/分班重组/升年级管理 |
| `#view=create-assignment` / `#view=create-contest` | 教师新建单题/多题作业（支持保存草稿、立即发布与实时算法标签分布预检）与新建 ACM/IOI 赛事 |
| `#view=create-problem` | 四标签：我的题目与版本（草稿回读、公开策略、文本/Checker/交互判题模式配置、导出 JSON）、编辑草稿与发布（含隐藏用例区拖拽配对）、**快捷导入**、参考解维护与 AST 结构查重对比 |
| `#view=ops` | 判题运维工作台：服务健康探针（`/healthz`）、按提交编号排查租约/故障与单条重判、以及按范围批量校正判题版本 |

## 多格式题目快捷导入

在教师视角的 **题目管理与出题（`#view=create-problem`）→ `快捷导入`** 标签页中，支持纯前端零依赖解析并批量写入后端（同时兼容 Chrome 109+）：

1. **`.zip` 题包（Hydro / UOJ / NOI 常见结构）**：浏览器原生解压 Store / Deflate，自动忽略 `__MACOSX/` 与 `.DS_Store`，读取 `problem.yaml` / `problem.json` / `config.yaml`、`problem_zh.md` / `problem.md`、测试点、可选 `checker`/`interactor` 及 `solution/*` 参考解。
2. **批量 `.in` / `.out` / `.ans` 文件**：支持直接拖入「快捷导入」区或「编辑草稿与发布」隐藏用例区上方的紧凑拖拽条，自动按自然序号配对（`1, 2, …, 10`）、区分样例与隐藏点、按 `10000` 基点自动配平 Subtask，并列出缺失配对的孤立文件。
3. **FPS `.xml`（FreeProblemSet）与 CodeNexus `.json`**：支持单题或多题批量解析；当多道中文标题题目生成相同英文前缀题号时自动追加 `-2`、`-3` 去重；附带的 `<solution>` 参考解自动映射为 `python3` / `cpp` 一并保存。已有题目支持一键「导出 JSON」以便迁移复用。
4. **Markdown 题面识别**：粘贴含标题、时空限制与样例代码块的 Markdown，一键拆解加入导入清单或直接填入表单。
5. **导入前校验与批量发布**：入库前实时显示样例数、隐藏点数、参考解数与体积校验（超出后端 `16 MiB` 草稿上限时明确告警），可自由修改题号/难度或单题「载入表单」，并按「仅保存草稿 / 班级私题 / 立即公开」一键批量写入后端。
