# 后端接入比赛

调用 `Store::publish_contest_with_options` 时设置 `ContestOptions.format` 为 `ContestFormat::Acm`、`ContestFormat::Ioi` 或 `ContestFormat::Oi`。已有比赛及 `publish_contest` 入口默认采用 ACM。规则和题目版本在发布时固定，同一赛事 ID 重试时，内核会核对赛制、选题和时间设置。

| 项目 | ACM | IOI |
| --- | --- | --- |
| 名次 | 按解题数降序、罚时升序，相同则并列 | 每题取选手的最高有效得分，各题相加，总分相同则并列 |
| 单题 | 从开赛到第一次 AC 的整分钟数，加上此前每次有效错误的 20 分钟罚时 | 满分 10000 基点，普通题按 0 或 10000 计分，子任务题使用 Worker 返回的实际基点 |
| 榜单字段 | `solved`、`penalty_minutes` | `total_basis_points`、`problem_basis_points`、满分题数 `solved` |

OI 在赛中隐藏判决与榜单，按每题最后一次正式提交计分。组织者解榜或配置赛后自动解榜后可查看成绩。

IOI 的 `problem_basis_points` 只包含有有效成绩的题。有效零分会显示为 `0`。待判、系统故障及赛后补题不参与正式计分。下调成绩的重判会重新计算该选手在此题上的最高分。客户端展示每题百分制成绩时，将基点除以 100。

赛题按版本固定 `limits.time_policy`。采用 `language_v1` 时，题面中的 `language_time_ms` 列出各语言的每例预算。Hack 分别按参考解和被挑战提交的语言计算时限。普通重判使用原评测版本，校正重判使用校正版的时限策略。[判题配置与校正重判](judge-admin-api.md)

`contests` 可按游标分页。`contest_info` 返回报名窗口、登录者的报名状态和赛制。报名时间使用数据库时间，开始时刻包含在窗口内，关闭时刻排除在窗口外。`contest_problems` 列出可读的固定版本，`scoped_problem` 返回题面和公开样例。组织者可在赛前预览，选手从开赛时起可读，赛后仍可补题。

通过 `publish_contest_with_eligibility` 发布限资格赛事时，可选择某学年的全校、某年级或某班，并附加明确邀请的学生 ID。学校管理员可选本校范围，任课教师可选本人负责的班级。邀请名单也可单独使用。首次发布时，每个明确邀请都必须对应已存在且启用的学生账号，否则整个发布事务回滚。内核在赛事发布事务中固定合资格名单，后续学年、分班和管理授权变化不会重算资格。同一赛事 ID 重试时，名单顺序和重复邀请不影响等价判断。旧发布入口仍发布开放赛事。

数据库升级会暂停旧赛事中明确邀请产生的资格。旧快照只存学生 ID，即使同一个 ID 来自名册和明确邀请，也无法从快照证明其来源。仅来自名册的资格继续有效。赛事组织者可调用 `pending_contest_invitations` 查看待确认名单，核实账号属于原本要邀请的学生后，调用 `confirm_contest_invitation` 逐个恢复资格。确认要求双方账号均已启用，同一邀请可安全重试。暂停期间保留历史报名、提交和成绩，报名状态、仅参赛者可见的赛题和榜单访问、提交权限及榜单名次均以当前有效资格为准。确认后会恢复已有的有效报名和对应成绩。赛事设置的旁观权限继续生效。

赛事目录和详情通过 `registration_eligible` 返回当前学生的资格。报名窗口和已报名状态分别通过 `registration_open` 与 `registered` 返回。响应中没有学校名册、班级名单或受邀者 ID。学生须完成报名才能提交；受邀本身不等于已报名。允许旁观的榜单仍按赛事设置显示已报名参赛者。

`contest_scoreboard` 和 `contest_scoreboard_batch` 使用相同的可见性规则。`spectator_scoreboard` 允许已登录的旁观者看榜。封榜时选手和旁观者只能看到封榜时刻之前收到的正式提交，组织者可看实时榜。赛事结束后组织者调用 `unfreeze_contest` 解榜。

复跑报名、私题权限、ACM 与 IOI 排名、封榜和重判的数据库验收，以及包含真实 Python Worker 的计分流程：

```sh
python3 scripts/verify_core.py --only contest_directory
python3 scripts/verify_core.py --only contest_eligibility
python3 scripts/verify_core.py --only contest_runtime
```
