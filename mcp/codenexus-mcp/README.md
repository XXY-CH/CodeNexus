# CodeNexus Official MCP Server (`codenexus-mcp`)

零外部依赖（Node.js 18+ 原生 ESM）的 CodeNexus V2 官方 MCP Server，让 Antigravity、Claude Desktop、Cursor、Codex 等 AI Agent 通过标准 MCP 协议直接安全地操作 CodeNexus OJ（命题造数据、查重、建赛/解榜、作业与学籍管理、受控运维重判、内置 AI 调用与审计查询）。

## 快速接入（推荐：使用受限作用域 API 密钥）

1. 在 CodeNexus 网页端进入 **个人主页 → AI 接入与密钥**，创建最小权限的 `cn_ak_...` 密钥（例如仅勾选 `read`、`problems:draft`、`ai:invoke`）。
2. 在你的 MCP 客户端配置中添加：

```json
{
  "mcpServers": {
    "codenexus": {
      "command": "node",
      "args": ["/path/to/CodeNexus/mcp/codenexus-mcp/server.mjs"],
      "env": {
        "CODENEXUS_BASE_URL": "http://127.0.0.1:8080",
        "CODENEXUS_API_KEY": "cn_ak_your_scoped_key_here"
      }
    }
  }
}
```

### 备选认证（账号密码会话）
若暂未生成 API 密钥，也可改传 `CODENEXUS_USERNAME` 与 `CODENEXUS_PASSWORD`（自动调用 `POST /v2/sessions` 并在 401 时刷新令牌）。建议生产环境优先使用受限 API 密钥，所有调用将自动写入 `codenexus_v2_api_key_audit`。

## 命题时限

`oj_save_problem_draft` 在 `limits` 中接受基础 CPU 毫秒数、内存 MiB 和时限策略。保存已有草稿前，用 `oj_get_problem_draft` 读取 `problem.limits` 并随草稿传回。下例为工具参数中的资源字段。

```json
{"limits":{"time_ms":1000,"memory_mib":128,"time_policy":"language_v1"}}
```

`language_v1` 按语言计算每例时限，最高 10000 ms。`oj_get_problem` 返回 `language_time_ms` 时可按语言 ID 查询，示例中的 `cpp` 为 1000 ms，`python3` 为 7005 ms。省略 `time_policy` 或传入 `uniform` 使用统一时限，读取 `limits.time_ms` 即可。已发布题目通过新版本变更策略。[标定表](../../docs/native-judge.md)

## 核心工具与安全护栏

- **只读查询 (`read`)**：`oj_health`、`oj_list_problems`、`oj_get_problem`、`oj_list_rankings`、`oj_my_profile`、`oj_get_user_profile`、`oj_list_announcements`、`oj_list_recent_submissions`、`oj_list_teacher_problems`、`oj_get_problem_draft`、`oj_list_contests`、`oj_get_contest_scoreboard`、`oj_list_classes`、`oj_list_assignments`、`oj_list_api_keys_and_audit`
- **命题与查重 (`problems:draft` / `problems:publish`)**：`oj_allocate_problem_ids`（原子分配 `P/B/T/U` 标准题号）、`oj_save_problem_draft`（省略 `problem_id` 自动分配）、`oj_set_draft_judge_mode`、`oj_publish_problem`、`oj_set_problem_publication`、`oj_replace_reference_solutions`（支持全部 5 种语言）、`oj_check_problem_similarity`
- **竞赛、讨论与教学 (`contests:manage` / `teaching:manage`)**：`oj_create_contest`（支持 ACM/IOI/OI、团队人数上限与 Hack 开关）、`oj_unfreeze_contest`（解榜 / 公布 OI 成绩，须 `confirm: true`）、`oj_contest_teams`（团队赛组队/加入/退出）、`oj_contest_scoreboard_replay`（赛后榜单动态回放事件流）、`oj_contest_hacks`（Hack 反例验证与全赛场 System Test 补测，补测须 `confirm: true`）、`oj_contest_appeals`（赛后成绩申诉与裁判仲裁）、`oj_contest_clarifications`、`oj_problem_discussions`、`oj_publish_assignment`、`oj_get_assignment_report`、`oj_manage_roster`（`initialize`/`regroup`/`promote` 须 `confirm: true`）、`oj_scan_student_plagiarism`（全 5 语言学生两两查重）、`oj_code_annotations`（逐行批注）、`oj_assignment_revision`（作业订正与复核）、`oj_assignment_extension`（个别延期）、`oj_grade_appeals`（成绩申诉与裁定）、`oj_class_tiers`（班级分层管理）、`oj_scoped_announcements`（班级/年级公告）、`oj_content_moderation`（讨论举报与内容审核）
- **内置 AI 与智能教研 (`ai:invoke` / `read` / `teaching:manage` / `problems:draft`)**：`oj_ai_generate_problem_draft`、`oj_ai_student_hint`（竞赛场景服务端硬禁止）、`oj_error_clusters`（作业/赛题错误聚类统计）、`oj_generate_review_kit`（一键生成结构化 Markdown 讲评教案）、`oj_recommend_next_problems`（知识漏洞与错题推题）、`oj_problem_variants`（同知识点变式题匹配与 AI 变式草稿生成）、`oj_growth_portfolio`（学生长期编程能力成长档案）
- **练习、协作与高危运维 (`practice:write` / `ops:manage`)**：`oj_submit_practice`（支持全 5 语言与编译诊断拉取）、`oj_start_virtual_contest`、`oj_wrong_book`（自动错题本与间隔复习计划）、`oj_code_drafts`（云端代码草稿同步）、`oj_code_templates`（自定义代码模板）、`oj_knowledge_mastery`（个人知识点掌握度图谱）、`oj_notifications_and_messages`（统一消息中心与私信）、`oj_study_groups`（团队与学习小组）、`oj_follows_and_feed`（用户关注与动态）、`oj_ops_status`、`oj_ops_submission`（`rejudge`/`correction` 须 `confirm: true`）、`oj_ops_announcements`（发布/下线全站公告须 `confirm: true`）、`oj_list_ops_accounts`（只读账号目录；账号改密/启停/角色变更强制仅限交互式会话）
