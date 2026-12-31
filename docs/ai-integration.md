# CodeNexus AI 与 MCP 高级接入架构

本文档描述 CodeNexus V2 当前已落地的三套 AI 集成与治理能力：**受限 API 密钥与审计日志**、**内置 OpenAI 兼容 AI 助手**，以及 **官方 MCP Server**。

---

## 1. 受限作用域 API 密钥（Scoped PAT）与审计日志

- **密钥格式**：`cn_ak_` + 43 位 URL-safe Base64（256-bit OS 熵，总长 49 字符）。数据库仅保存带独立域前缀的 HMAC-SHA256 / SHA-256 摘要，明文仅在创建时返回一次。
- **8 档细粒度作用域**（学生仅可申请前三项子集，教师可申请全部）：
  | 作用域 | 覆盖能力 |
  | :--- | :--- |
  | `read` | 公开题库、练习榜/比赛榜、个人主页、班级作业、比赛榜单、草稿只读、密钥与审计查询 |
  | `practice:write` | 提交代码、样例试跑、收藏、题单、榜单昵称、比赛报名与参赛提交 |
  | `problems:draft` | 教师题目草稿读写、判题模式、参考解维护、算法相似度查重 |
  | `problems:publish` | 发布题目草稿与变更公开/私有状态 |
  | `contests:manage` | 创建比赛、解榜（自动触发赛后 Elo 结算） |
  | `teaching:manage` | 发布班级作业、Homework、年级学籍初始化/分班/升学 |
  | `ai:invoke` | 调用课堂 AI 教学分析、AI 辅助出题、学生受控引导提示 |
  | `ops:manage` | 运维提交查询、单条重判与批量勘误重判（仍严格受 `site_operators`/`school_admins` 数据库授权约束） |
- **防提权硬护栏**：
  - API 密钥永远不会越权超过所属账号的 `Role` 或数据库运维授权。
  - `POST /v2/me/api-keys` 与 `DELETE /v2/me/api-keys/{key_id}` 仅允许交互式登录会话操作，API 密钥本身无法创建或吊销其他密钥（固定返回 `403` 并写入审计日志）。
- **全量审计**：网关中间件 `enforce_api_key_scope` 自动拦截所有携带 `Authorization: Bearer cn_ak_...` 的 `/v2/*` 请求，校验所需作用域并将每次允许或拒绝（含 `403`）记录写入 `codenexus_v2_api_key_audit`，同时更新 `last_used_at`。
- **管理入口**：网页端 **个人主页 → AI 接入与密钥**（教师也可从出题工作台右上角「AI 密钥与 MCP」直达）。

---

## 2. 内置 OpenAI 兼容 AI 能力

只需为 `codenexus-web` 配置一套 OpenAI 兼容端点环境变量即可同时启用全部 3 项内置 AI 能力（保留对原有 `CODENEXUS_WEB_ANALYSIS_*` 的向后兼容）：

```bash
export CODENEXUS_AI_ENDPOINT="https://api.openai.com/v1/chat/completions" # 或 http://127.0.0.1:11434/v1/chat/completions
export CODENEXUS_AI_MODEL="gpt-4o-mini"
export CODENEXUS_AI_API_KEY="sk-..." # 本机模型可省略
```

- **SSRF 与传输安全**：公网主机强制 HTTPS 并做 DNS 解析固定（阻断内网/云元数据 IP 与重定向）；仅本机 `localhost` / `127.0.0.1` / `[::1]` 允许 HTTP。
- **三项内置接口**：
  1. `GET /v2/ai/status`：查询模型就绪状态。
  2. `POST /v2/teacher/ai/problem-draft`（教师 + `ai:invoke`）：根据知识点与目标难度生成包含题面 Markdown、样例、隐藏测试点与参考解的结构化草稿，在「出题与版本管理 → 编辑草稿」中可一键回填表单。
  3. `POST /v2/ai/hint`（登录用户 + `ai:invoke`）：在公开练习与班级作业做题页提供 L1（思路启发）/ L2（算法复杂度）/ L3（边界与报错排查）三级苏格拉底式引导，严禁输出直接 AC 代码；**正式比赛场景（`context="contest"`）后端硬拦截 `403 contest_ai_disabled` 且前端隐藏入口**。
  4. `POST /v2/classes/{class}/assignments/{assignment}/analysis`（教师 + `ai:invoke`）：既有脱敏班级聚合教学洞察分析。

---

## 3. 官方 MCP Server 与 OpenAPI 3.1

v2.0.2 的 `oj_save_problem_draft` 支持 `limits.time_policy`。维护已有草稿时先用 `oj_get_problem_draft` 读取完整 `problem.limits`，保存时一并传回。省略策略会选用统一时限。按语言调整的版本通过 `oj_get_problem` 返回 `language_time_ms`。[MCP 参数示例](../mcp/codenexus-mcp/README.md)

- MCP Server 位于 [`mcp/codenexus-mcp/server.mjs`](../mcp/codenexus-mcp/server.mjs)，参见 [`mcp/codenexus-mcp/README.md`](../mcp/codenexus-mcp/README.md)。
- 完整 HTTP 契约同步维护在 [`docs/openapi.yaml`](openapi.yaml)。
