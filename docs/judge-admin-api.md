# 判题配置与校正重判

## 教师设置判题模式

`PUT /v2/teacher/problems/{id}/draft/judge?revision={revision}` 原子替换已有草稿的判题模式。请求使用 Web 会话和同源 `Origin`，成功返回 `204`。

| 请求体 | 判题方式 |
| --- | --- |
| `{"mode":"text"}` | 比较输出文本 |
| `{"mode":"checker","source":"..."}` | 执行 Python `check(problem_input, expected, actual)` |
| `{"mode":"interactive","source":"..."}` | 执行 Python `interact(problem_input, expected, send_line, read_line)` |

源码以 UTF-8 计最多 64 KiB，不能为空或包含 NUL。每个版本只使用一种模式。保存题面和测试包的草稿接口会保留已设置的模式。作者通过草稿或已发布版本的详情读取 `checker_source` 和 `interactor_source`，未设置的字段为 `null`。学生题面和状态接口只使用各自原有的公开字段。

学生调用配置接口返回 `403`。其他教师或请求不存在的草稿时返回 `404`。作者尝试修改已发布的判题配置时返回 `409`，修改应保存为新版本。

时限策略属于题包的 `limits`。通过 `PUT /v2/teacher/problems/{id}/draft?revision={revision}` 保存 `time_ms`、`memory_mib` 和 `time_policy`。`language_v1` 解析选手语言的 CPU 时限，`uniform` 使用基础时限。修改判题器的请求只配置模式与源码。[教师出题](backend-api.md#教师出题)

## 公开样例反馈

`POST /v2/sample-runs` 使用请求范围可见的固定版本、该版本的限额和所选公开样例。返回的 `judge_mode` 为 `text`、`checker` 或 `interactive`，历史结果读取时默认为 `text`。

文本模式可返回 `first_different_line`。checker 模式以 checker 的布尔返回值决定结果并保留选手输出预览，差异行始终为 `null`。交互模式执行完整行协议，`actual` 和 `first_different_line` 均为 `null`。Checker 与交互器使用原生节点的 Python 工具链，独立于选手执行。原生计量可用时，`judged_cpu_time_us` 对应该语言限额，`cpu_time_us` 还包含启动与清理。样例结果仅供提交者读取，正式提交仍由 Worker 使用正式题包判分。

## 运维校正重判

`POST /v2/ops/corrections` 需要站点运维权限。带 `?school_id={school_id}` 时，需该校管理员权限，且只能选择该校班级的作业。

```json
{
  "context": {"kind": "assignment", "class_id": "class-id", "assignment_id": "week-1"},
  "problem_id": "sum",
  "original_revision": "v1",
  "expected_judge_revision": "v1",
  "judge_revision": "v2",
  "request_id": "rejudge-sum-week-1"
}
```

站点运维也可使用 `{"kind":"practice"}` 或 `{"kind":"contest","contest_id":"..." }`。作用范围内的题目绑定、提交回执和原始版本保持不变，目标版本用于本批历史提交和该范围内之后收到的提交。首次校正时，`expected_judge_revision` 使用原始版本，之后使用当前生效的判题版本。Worker 按 `judge_revision` 的测试数据和语言时限策略重新执行。数据库在同一个事务中记录校正请求与每条受影响提交此前的判题状态，旧 Worker 尝试不能覆盖重排队后的结果。

| 状态码 | 响应 |
| --- | --- |
| `202` | `{"outcome":"requeued","submissions":1}`，计数允许为零 |
| `200` | `{"outcome":"already_requested","submissions":1}`，同一运维账号以原参数重试 |
| `409` | 当前判题版本与预期不一致时返回 `{"outcome":"revision_changed"}`，将已用请求键用于不同参数也返回 `409` |
| `400` | 无效参数、无效请求键或目标与当前判题版本相同 |
| `401` / `403` | 会话无效或缺少权限 |
| `404` | 作用范围、原始绑定或目标版本不可用 |

`request_id` 长度为 1 到 128 字符，限 ASCII 字母、数字、`-`、`_` 和 `.`。请求键按运维账号区分，并发重试返回同一批次的提交计数。可通过既有 `GET /v2/ops/submissions/{id}` 查询单条提交的 `revision`、`judge_revision` 和审计次数。

运行 `cargo build --release --bins` 和 `python3 scripts/verify_judge_admin_http.py` 可在本地 PostgreSQL、Web、样例服务与 Worker 上复验。
