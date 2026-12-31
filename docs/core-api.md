# CodeNexus Rust API 参考

后端通过 `codenexus_core::runtime::store::Store` 读写 PostgreSQL，核心领域模型与分层设计见 [Core 内核文档](core-overview.md)。同源网关 `codenexus-web` 现已通过 HTTP 暴露浏览器会话、公开刷题、榜单、收藏与题单、教师出题、校级名册、单题与多题作业、课堂分析、结构相似题复核、赛事以及运维单条重判／按范围校正重判，并将公开样例试跑转发给专用执行进程；可信建号与校级／运维角色配置入口仍由 Rust 与受信任运维端调用。HTTP 接入方式见 [浏览器 HTTP 接入](backend-api.md) · [OpenAPI](openapi.yaml) · [Web 前端指南](frontend-guide.md)。

方法表省略 `&mut self` 和返回值外层的 `runtime::Result<T>`。类型名默认位于 `runtime::store`，除非另有标注。仓库内运行 `cargo doc --locked --no-deps --open` 可查看完整类型和签名。下面的 `actor`、`viewer`、`principal` 均为 `&identity::Principal`，ID、版本和键的只读参数均为 `&str`。

## 连接、会话与权限

`Store::connect(url)` 持有一条同步 PostgreSQL 连接，`connect_for_reads(url)` 另设 5 秒连接及语句超时。两者使用 `NoTls`。`init()` 通过事务级 advisory lock 串行化初始化，schema 变更在一个事务内提交。异步应用将同步数据库操作放入有界阻塞线程池，按连接独占使用一个 `Store`。

| 调用 | 返回和约束 |
| --- | --- |
| `register_student(id, password)` | `Registration::{Created, IdUnavailable, Invalid}`。并发申请同一 ID 只有一个创建成功。 |
| `open_session(id, password)` | `Session { principal, token }`。从持久化账号验证密码，令牌有效期 12 小时，数据库存令牌摘要。凭证无效可通过 `identity::LoginError` 识别。 |
| `session_principal(token)` | `Option<Principal>`。令牌缺失、失效、已撤销或账号已停用时无身份。每个用户请求重新查会话。 |
| `close_session(token)` | `()`。撤销该令牌，可重试。浏览器网关使用该入口处理注销。 |
| `create_account(id, role: Role, password)` | `()`。可信账号配置入口，重复创建返回错误。 |
| `set_account_enabled(id, enabled: bool)`、`reset_account_password(id, password)` | `()`。可信维护入口。停用账号或重置密码与撤销该账号会话一起提交。 |
| `purge_expired_sessions()` | 删除已过期会话的条数 `u64`。 |

登录角色为 `Role::Student` 或 `Role::Teacher`，历史 `admin` 登录角色映射为教师。校级权限由 `set_school_admins(school_id, teacher_ids: &[String])` 配置，站点运维权限由 `set_site_operator(teacher_id, enabled)` 单独授予教师。教师出题按作者，课堂按发布时的学生和教师名单，比赛按组织者、当前有效报名及赛程规则。请求参数只承载所选业务对象，身份来自会话；使用独立账号库时，`identity::login(&AccountRecord, password)` 只接收服务端加载的账号记录。

## 公开题库、成长和收藏

| 调用 | 参数及返回 |
| --- | --- |
| `guest_catalog(filter: &CatalogFilter, limit: u16)`、`public_catalog(viewer, filter, limit)` | `CatalogPage { problems, next }`。使用 `filter.after = next` 翻页，`limit` 为 1–100。筛选字段为 `problem_id`（精确）、`title`（不区分大小写的子串）、`difficulty`、`tag`。登录后可选 `solved` 或 `progress: PracticeProgress`，两者互斥。进度有 `Unattempted`、`Attempted`（有提交且未通过）和 `Solved`。 |
| `public_problem(id)`、`scoped_problem(viewer, scope: &SubmissionContext, problem)` | `Option<ProblemDetail>`，含题目元数据、题面、公开样例 JSON 和资源限制。启用语言倍率时 `language_time_ms` 列出各语言的实际 CPU 毫秒数。公开场景读当前可见版本，课堂和比赛读按权限绑定的版本。 |
| `public_solved_count(viewer)`、`public_solved_by_difficulty(viewer)` | 分别为总数及 `BTreeMap<String, i64>`。按当前公开目录统计不同题目的通过证据。等级使用 `progression::user_level(public_solved: usize)` 得到 `UserLevel`。 |
| `create_problem_list(viewer, key, title)`、`rename_problem_list(viewer, key, title)`、`delete_problem_list(viewer, key)` | `bool`。创建时 `false` 表示键已存在，改名及删除时表示没有对应的本人题单。 |
| `my_problem_lists(viewer, after: Option<&str>, limit: u16)` | `PersonalListsPage { lists, next }`。每项含 `key`、`title`。 |
| `save_problem(viewer, shelf: ProblemShelf, problem_id)`、`remove_saved_problem(viewer, shelf, problem_id)`、`saved_problems(viewer, shelf, after, limit)` | `shelf` 为 `Favorites` 或 `List(key)`。保存返回是否存在可用题目及题单，重复保存可成功。移除可重复调用。列表返回分页的 `CatalogPage`，展示题目的当前公开版本。 |

## 正式交题与查分

| 调用 | 参数及返回 |
| --- | --- |
| `submit_public_practice(principal, problem, revision, key, language: ide::Language, source)` | `PracticeReceipt`。使用当前公开版本，数据库记录首次收件时间。键按账号隔离，支持 1–128 字节 ASCII 字母、数字和 `-_.`。题目和版本最多 256 字节，源码需有非空白内容且最多 64 KiB。 |
| `submit_practice_batch(requests: &[(&str, &PracticeInput)])` | `Vec<Option<PracticeReceipt>>`，按原顺序。每项传会话令牌和包含 `problem_id, revision, request_id, language, source` 的对象。语言 ID 取自 `enabled_judge_languages`，批次上限为 `MAX_PRACTICE_BATCH`。`None` 表示该项无有效会话。 |
| `enqueue_assignment(principal, formal: &FormalSubmission)` | `()`。要求学生是收件人本人、在作业发布名单内且题目和版本匹配。使用可信后端记录的 `JobReceipt.received_at`（Unix 秒）划分按时与迟交。 |
| `enqueue_contest(principal, formal: &FormalSubmission)` | `()`。要求学生本人、当前有效报名、比赛已开始，且题目及版本匹配。数据库确定收件时间，结束前为正式参赛，结束后为赛后补题。 |
| `status(principal, id)`、`status_batch(requests: &[(&str, &str)])` | 单项返回 `Option<Status>`。合批传令牌与编号，按输入顺序返回 `Vec<runtime::poll::PollOutcome>`，每项为 `Unauthorized`、`NotFound` 或 `Found(Status)`，上限为 `runtime::poll::MAX_BATCH_SIZE`。 |
| `submission_history(principal, before: Option<&HistoryCursor>, limit: u16)` | `HistoryPage { entries, next }`。用 `next` 继续向较旧记录翻页。游标包含 `received_at` 和 `submission_id`。 |
| `own_submission_source(principal, id)` | `Option<SubmissionSource>`，含原始源码、语言、题目和原绑定版本。 |
| `own_judge_details(principal, id)`、`own_compilation_diagnostic(principal, id)` | 当前尝试的 `Option<JudgeAttemptDetails>` 或编译诊断 `Option<TextPreview>`。详情包含实际评测版本、组和用例分项。诊断限收件人本人当前的编译错误，HTTP 编译诊断沿用赛事详情的可见性规则。 |

正式提交和对应语言的任务原子写入。公开练习首次接收返回 `Queued(id)`，相同账号、键及内容重试仍返回相同编号，即使版本后来下架或语言被禁用。改变题目、版本、语言或源码后需换键。批量练习逐项分类，调用因连接故障丢失响应时可以复用原键重试。课堂和比赛复用原客户端动作对应的服务端收件编号，课堂重试也复用原收件时间。场景接口每次入队前检查权限，内容与范围一致的既有编号可重试。比赛重试保留首次收件信息。

`Status.state` 为 `queued`、`running` 或 `finished`。终态中的 `result` 可为 `system_error`。分数以基点表示，`10000` 代表满分，系统故障或尚无结果时分数为空。`enabled_judge_languages()` 读取当前正式交题语言，`set_cpp_enabled(bool)` 属于可信配置。`enqueue(formal)`、`enqueue_public_batch(&[&FormalSubmission])` 属于可信收件入口，调用方负责公开访问授权校验。

以下两个函数分别演示会话内公开练习和按场景交题。后端应从可信入口传入稳定的 `JobReceipt`；`expected_revision` 可取客户端打开题面时得到的版本，用于检测题面已更新。

```rust
use codenexus_core::{
    ide::{self, AuthorizedProblem, JobReceipt, Language},
    identity::Principal,
    judging::SubmissionContext,
    runtime::{store::{PracticeReceipt, Store}, Result},
};

fn public_submit(
    store: &mut Store,
    token: &str,
    problem_id: &str,
    revision: &str,
    retry_key: &str,
    source: &str,
) -> Result<Option<PracticeReceipt>> {
    let Some(principal) = store.session_principal(token)? else { return Ok(None) };
    let receipt = store.submit_public_practice(
        &principal, problem_id, revision, retry_key, Language::Python3, source,
    )?;
    Ok(Some(receipt))
}

fn scoped_submit(
    store: &mut Store,
    principal: &Principal,
    scope: SubmissionContext,
    problem_id: &str,
    expected_revision: &str,
    receipt: JobReceipt,
    language: Language,
    source: String,
) -> Result<()> {
    let detail = store.scoped_problem(principal, &scope, problem_id)?
        .ok_or("problem unavailable in this scope")?;
    if detail.entry.revision != expected_revision {
        return Err("problem revision changed".into());
    }

    let problem = AuthorizedProblem::new(
        detail.entry.problem_id, detail.entry.revision, scope.clone(), [language], [],
    )?;
    let formal = ide::submit(principal, &problem, receipt, language, source)?;
    match scope {
        SubmissionContext::ClassAssignment { .. } => store.enqueue_assignment(principal, &formal),
        SubmissionContext::Contest { .. } => store.enqueue_contest(principal, &formal),
        SubmissionContext::PublicPractice => Err("use the public practice entry point".into()),
    }
}
```

`AuthorizedProblem` 封装服务端已解析的版本和场景，`ide::submit` 验证源码并构造 `FormalSubmission`。示例仅给出请求所选语言，最终的全局启用校验由入队事务完成。

## IDE 样例试跑

1. 解析会话及 `judging::SubmissionContext`，调用 `prepare_scoped_sample(principal, &scope, enabled: &[Language], request: SampleRequest)`。请求含 `problem_id, revision, sample_id, language, source, receipt`。后端提供试跑执行池支持的语言，按授权后的题面版本选取服务端保存的公开样例。返回 `None` 表示不可读或版本不一致。
2. 释放数据库连接，在独立有界执行池调用 `PreparedSample::execute(self, image: &str)`。镜像由服务端按语言配置。得到的 `CompletedSample::feedback()` 返回可序列化的 `runtime::runner::SampleExecution`。
3. 调用 `save_sample_result(&completed)` 保存结果，再由 `sample_result(principal, job_id)` 读取本人的 `Option<SampleExecution>`。重复写入完全相同的结果可成功，同编号不同拥有者或结果会失败。重复执行可能产生不同的反馈，重试保存时复用第一次执行结果。

试跑使用公开样例，并与正式任务、通过数、比赛榜单和课堂成绩独立。展示可使用有限长的输入、预期输出和实际输出预览，编译或运行失败有单独判定。网关中的学生试跑请求由独立进程同步完成并保存，按服务端编号回查。请求和反馈字段见 [公开样例试跑](backend-api.md#公开样例试跑)。

## 教师出题

`PublicProblem` 包含 `problem_id, revision, title, statement, difficulty, tags, samples`。资源配置使用 `runtime::runner::ExecutionLimits`，隐藏测试使用 `runtime::TestCase { input, expected }`，可选子任务使用 `runtime::Subtask`。每个发布版本支持 1–256 个隐藏用例，输入与期望输出分别最多 16 MiB，全包最多 128 MiB，禁止 NUL。[判题题包及子任务](judge-operations.md#题包大小)

| 调用 | 返回和约束 |
| --- | --- |
| `save_problem_draft(actor, problem: PublicProblem, cases: &[TestCase])`、`save_problem_draft_with_limits(actor, problem, cases, limits)`、`save_problem_draft_with_scoring(actor, problem, cases, limits, subtasks: &[Subtask])` | `()`。教师保存本人草稿。题目归首个成功保存该题的教师，同一未发布版本可更新。 |
| `set_draft_checker(actor, problem, revision, source: Option<&str>)`、`set_draft_interactor(actor, problem, revision, source)` | `()`。修改本人草稿的评测程序，`None` 清除对应配置。两种模式互斥。[评测程序约定](special-judge.md) |
| `problem_draft(actor, problem, revision)`、`authored_problem_version(actor, problem, revision)` | `Option<DraftDetail>`。分别读取本人的草稿和已发布版本。响应含隐藏用例及评测程序源码，仅用于教师授权界面。 |
| `authored_problem_ids(actor, after: Option<&str>, limit: u16)`、`teacher_problem_revisions(actor, problem, after_revision: Option<&str>, limit: u16)` | `Vec<String>`、`Vec<TeacherRevision>`。按题目 ID 或版本游标翻页。 |
| `publish_problem_draft(actor, problem, revision, visibility: ProblemPublication)` | `()`。题面和判题包一起发布，草稿移除。发布后修改内容要新版本。重复发布按当前记录的可见性确认成功。 |
| `set_problem_publication(actor, problem, revision, visibility)` | `()`。修改本人已发布版本的公开时间。枚举为 `Scoped`、`PublicNow`、`PublicAt(unix_seconds)`。课堂和赛事绑定继续使用原版本。 |

`ExecutionLimits::new(time_ms, memory_mib)?` 默认使用 `TimePolicy::Uniform`。调用 `.with_time_policy(TimePolicy::LanguageV1)` 可保存按语言调整的策略。持久化时传入基础限额，执行时用 `limits.for_language(language)` 解析实际预算。重新发布同一题号和版本时，策略也参与一致性检查。[九语言时限标定](native-judge.md)

`ProblemPublication`、`DraftDetail`、`TeacherRevision` 从 `runtime::store::catalog` 导入。可信导入端调用 `publish(problem, revision, cases)` 或 `publish_judge_package(problem, revision, cases, limits, subtasks)` 写不可变题包，再用 `publish_public_problem(PublicProblem)` 发布公开题面。

浏览器支持作者草稿、版本和可见性管理。HTTP 作者响应提供隐藏用例和子任务，评测程序配置及源码使用 Rust 入口。[教师出题 HTTP](backend-api.md#教师出题)

## 分班、作业与教学分析

| 调用 | 参数及返回 |
| --- | --- |
| `set_school_admins(school_id, teacher_ids: &[String])`、`school_admins(school_id)` | 可信配置端替换该校授权名单，或读取 `administration::SchoolAdministrators`。 |
| `roster_snapshot(actor, scope: &RosterScope)` | 校级管理员查阅 `Option<RosterSnapshot>`。`roster::RosterScope` 包含学校、学年和年级。 |
| `initialize_roster(actor, scope, classes: Vec<ClassRoster>)`、`regroup_roster(actor, source, classes)`、`promote_roster(actor, source, teachers: BTreeMap<ClassLabel, BTreeSet<String>>)` | 返回变更后的 `RosterSnapshot`。按校级权限在事务中初始化、重分班或创建下一学年年级名册，检查学生、教师账号及成员约束。 |
| `my_classes(principal, academic_year: Option<u32>)` | `Vec<MyClass>`。按账号身份查询其学生或教师班级，可按学年过滤。 |
| `publish_roster_assignment(actor, scope, label: ClassLabel, assignment: AssignmentDefinition)` | 返回班级 ID。传 `assignment_id, problem_id, revision, deadline`。发布时固定题目版本、学生和教师。后端从持久化名册起步，也可用 `publish_assignment(actor, &RosterSnapshot, label, assignment)` 接入可信名册快照。 |
| `my_assignments(principal, class_id, after: Option<&str>, limit: u16)`、`assignment_detail(principal, class_id, assignment_id)` | `AssignmentPage` 或 `Option<AssignmentDetail>`。按发布时授权返回班级作业。 |
| `my_assignment_grade(principal, class_id, assignment_id)`、`assignment_report(actor, class_id, assignment_id)` | `Option<LearnerAssignmentReport>` 或 `Option<AssignmentReport>`。学生看本人，教师看发布范围内全班。按时和迟交取各自最高分，同分取最早提交，并有待判和系统失败标识。 |
| `assignment_submission_history(actor, class_id, assignment_id, learner_id, before: Option<&HistoryCursor>, limit: u16)`、`assignment_submission_source(actor, class_id, assignment_id, submission_id)` | `Option<HistoryPage>`、`Option<AssignmentSubmissionSource>`。作业教师查询该范围的历史和原始源码，学生可查本人的作业历史。 |
| `assignment_judge_history(actor, class_id, assignment_id, submission_id)` | `Vec<JudgeAttemptDetails>`。作业教师查询该提交已记录的判题尝试。 |
| `export_assignment_grades_csv(actor, class_id, assignment_id: Option<&str>)` | `Option<String>`，教师导出一个作业或本人有权访问的该班作业 CSV。 |
| `assignment_aggregate(actor, class_id, assignment_id)` | `Option<ClassroomAggregate>`。按作业发布快照授权，读取参与、有效评测和标签统计。调用结束后可归还数据库连接，再调用 `classroom::analyze`。 |
| `assignment_analysis(actor, class_id, assignment_id, provider: Option<&dyn InsightProvider>)` | `Option<ClassroomAnalysis>`。同步便捷入口。`classroom` 提供可选 `InsightProvider` 和阻塞的 `OpenAiProvider`。外部建议的缺失或失败由结果枚举表达。 |

作业发布在事务内创建绑定，同一班级及作业 ID 的一致重试返回相同班级。新绑定允许当前公开版本、教师本人已发布版本或获授权的无作者旧版本。旧版本的可信授权入口为 `set_legacy_problem_grant(problem, revision, teacher, granted)`，撤销保留既有作业和赛事绑定。`similarity::compare_problems` 可比较同语言参考解的语法结构，入参中的 `similarity::Language` 属于相似度模块。

## 比赛

| 调用 | 参数及返回 |
| --- | --- |
| `publish_contest(actor, contest: ContestDefinition)`、`publish_contest_with_options(actor, contest, options: ContestOptions)`、`publish_contest_with_eligibility(actor, contest, options, eligibility: ContestEligibility)` | 教师发布并成为组织者，返回 `()`。定义含 `contest_id, starts_at, ends_at, freeze_at, problems`，题目项含题目 ID 和版本。可选标题、ACM/IOI、报名时段和旁观榜。资格可开放，也可按学校、年级、班级名册或逐名邀请限定。 |
| `contests(viewer, after: Option<&str>, limit: u16)`、`contest_info(viewer, contest_id)` | `ContestListing`、`Option<ContestInfo>`。含资格、报名状态、报名时段和规则。 |
| `register_contest(principal, contest_id)` | `()`。符合资格的学生在报名期内报名，已报名且资格仍有效可以重试。 |
| `contest_problems(viewer, contest_id)` | `Vec<ContestProblemVersion>`。按赛事权限列出绑定题目，再用 `scoped_problem` 取具体题面。 |
| `submit_contest(principal, contest_id, problem_id, revision, key, language, source)` | `ContestSubmissionReceipt`。要求当前有效报名、比赛已开始、题目及版本符合绑定。成功返回 `Queued { id, received_at_us, official }`，收件时间为数据库 Unix 微秒。键在当前账号和赛事内唯一。一致重试返回原收件，内容不同返回 `Conflict`。 |
| `contest_scoreboard(viewer, contest_id)`、`contest_scoreboard_batch(contest_id, viewers: &[&Principal])` | `Option<ContestScoreboard>`、`Vec<Option<Arc<ContestScoreboard>>>`。按当前查看者权限和冻结状态投影。批量结果与查看者顺序一致。 |
| `unfreeze_contest(actor, contest_id)`、`contest_judge_history(actor, contest_id, submission_id)` | 组织者赛后解榜，或查询该提交的 `Vec<JudgeAttemptDetails>`。 |
| `pending_contest_invitations(actor, contest_id)`、`confirm_contest_invitation(actor, contest_id, learner_id)` | 组织者读取升级后待确认的邀请 ID，或确认对应已启用学生账号。 |

赛事配置、绑定版本和受限资格快照在一次事务内写入。同一编号用一致配置可重试，改变配置或题目版本会返回错误。新绑定使用与作业相同的版本授权规则。报名窗口和比赛窗口使用数据库时钟，ACM 罚时、IOI 得分、冻结与赛后补题规则见[赛事接口](contest-core.md)。

## 运维、迁移与 Worker

| 调用 | 参数及返回 |
| --- | --- |
| `operational_submission(actor, scope: OperationScope, id)`、`operational_judge_history(actor, scope, id)` | `Option<OperationalSubmission>` 或 `Vec<JudgeAttemptDetails>`，含原绑定和实际判题版本及尝试记录。范围为 `School(school_id)` 或 `Site`。校级仅限本校课堂，站点覆盖公开练习、课堂和比赛。 |
| `rejudge_submission(actor, scope, id, key)` | `RejudgeOutcome::{Requeued, AlreadyRequested, NotFound}`。使用当前实际判题版本，键作用域为同一操作人及提交编号。 |
| `rejudge_with_correction(actor, scope, request: CorrectionRequest)` | `CorrectionOutcome`。指定 `context, problem_id, original_revision, expected_judge_revision, judge_revision, key`。同参数重试返回首次操作的数量，过期的预期版本返回 `RevisionChanged`，同键改参返回错误。 |
| `legacy_history(principal, instance, before: Option<i64>, limit: u16)`、`legacy_history_page(principal, instance, before, limit)` | 分别返回 `Vec<LegacyReceipt>` 和 `LegacyHistoryPage { entries, next }`。只读本人映射到当前公开题的历史记录，按原始提交 ID 倒序。还有记录时将 `next` 传给 `before`。[UOJ 导入及证据语义](uoj-import.md) |
| `claim(lease_secs: i32)`、`claim_for(language, lease_secs)`、`claim_case(&Claim, index: usize)` | Worker 领取 `Option<Claim>`，按用例索引取 `TestCase`。默认 `claim` 面向 Python。领取含源码、有效版本、子任务和判题程序。 |
| `renew(&Claim, lease_secs)`、`finish(&Claim, result)`、`finish_scored(&Claim, result, points)`、`finish_system_error(&Claim, fault)`、`finish_judged(&Claim, details, fault, diagnostic)`、`finish_compilation_error(&Claim, diagnostic)` | Worker 延长领取或写回结果，返回是否应用。判题结果与逐点记录原子提交，过期或已收回的领取不能覆盖新结果。 |

重判事务记录审计、撤销旧领取并等待新结果，原编号、源码和收件时间保留。任务等待新结果时，旧分数停止参与课堂成绩、成长统计和比赛排名。校正可同时影响该场景后续的新提交。权限、基础设施故障及校正后的数据可见性见[判题运维](judge-operations.md)。

## 错误与响应约定

| Rust 结果 | 后端处理 |
| --- | --- |
| `session_principal` 返回 `None` 或 `PollOutcome::Unauthorized` | 现有 HTTP 返回 401。 |
| 读取返回 `None` 或 `PollOutcome::NotFound` | 对象缺失或超出查看权限。现有 HTTP 的单对象查询返回 404。列表按各接口返回空列表或权限错误。 |
| `PracticeReceipt::{Queued, Invalid, Conflict, Unpublished, LanguageDisabled}` | 现有 HTTP 分别返回 202、400、409、404、422。`Queued` 携带可查询编号。 |
| `Registration::{Created, IdUnavailable, Invalid}` | 现有 HTTP 分别返回 201、409、400。 |
| `Err(RuntimeError)` | `RuntimeError` 为 `Box<dyn Error + Send + Sync>`。可识别的类型包括 `identity::LoginError`、`ide::IdeError` 和 PostgreSQL 错误。部分教师和运维接口使用诊断文本，后端应为公开接口定义稳定的错误响应。 |

持久化业务优先使用 `Store`。独立的 `assignment`、`administration`、`roster`、`judging`、`feedback`、`progression`、`similarity` 和 `uoj` 模块也提供领域类型或计算函数，调用这些函数只处理传入的数据，本身没有数据库持久化和会话校验。
