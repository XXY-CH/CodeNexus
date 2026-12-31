use crate::ide::Language;
use crate::identity::Role;
use crate::runtime::store::catalog::problem_similarity::SavedReference;
use crate::runtime::store::limits_from_row;
use crate::runtime::store::outbox::enqueue_notification_tx;
use crate::runtime::{RunResult, TestCase};
use serde_json::Value;

use super::*;

impl Store {
    // ── D4: Hack & Post-Contest System Test Rejudge ─────────────────────────

    pub fn list_contest_hacks(
        &mut self,
        viewer: &Principal,
        contest_id: &str,
    ) -> Result<Vec<ContestHackRecord>> {
        if contest_id.is_empty() || contest_id.contains('\0') {
            return Err(ContestAdvancedError::NotFound.into());
        }
        let Some(crow) = self.client.query_opt(
            "SELECT organizer_id, ends_at, spectator_scoreboard,
                    floor(extract(epoch FROM statement_timestamp()))::bigint AS now_ts,
                    EXISTS (
                        SELECT 1 FROM public.codenexus_v2_active_contest_registrations
                        WHERE contest_id = $1 AND learner_id = $2
                    ) AS registered, format, unfrozen, freeze_at
             FROM public.codenexus_v2_contests
             WHERE contest_id = $1",
            &[&contest_id, &viewer.id()],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let organizer_id: String = crow.get(0);
        let ends_at: i64 = crow.get(1);
        let spectator: bool = crow.get(2);
        let now_ts: i64 = crow.get(3);
        let registered: bool = crow.get(4);
        let is_organizer = viewer.role() == Role::Teacher && organizer_id == viewer.id();
        if !is_organizer && !registered && !spectator {
            return Err(ContestAdvancedError::NotFound.into());
        }
        check_results_visible(is_organizer, crow.get(5), crow.get(6), crow.get(7), now_ts)?;
        let ended = now_ts >= ends_at;

        let rows = self.client.query(
            "SELECT id, contest_id, problem_id, revision, hacker_id,
                    target_submission_id, target_learner_id, hack_input,
                    status, verdict, detail, appended_to_tests, created_at, judged_at
             FROM public.codenexus_v2_contest_hacks
             WHERE contest_id = $1
             ORDER BY created_at DESC, id DESC
             LIMIT 200",
            &[&contest_id],
        )?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let hacker_id: String = row.get(4);
            let show_input = is_organizer || ended || hacker_id == viewer.id();
            let preview = if show_input {
                let raw: Vec<u8> = row.get(7);
                let text = String::from_utf8_lossy(&raw);
                let snippet: String = text.chars().take(240).collect();
                Some(snippet)
            } else {
                None
            };
            out.push(ContestHackRecord {
                id: row.get(0),
                contest_id: row.get(1),
                problem_id: row.get(2),
                revision: row.get(3),
                hacker_id,
                target_submission_id: row.get(5),
                target_learner_id: row.get(6),
                status: row.get(8),
                verdict: row.get(9),
                detail: row.get(10),
                appended_to_tests: row.get(11),
                hack_input_preview: preview,
                created_at: row.get(12),
                judged_at: row.get(13),
            });
        }
        Ok(out)
    }

    pub fn list_hackable_targets(
        &mut self,
        viewer: &Principal,
        contest_id: &str,
        problem_filter: Option<&str>,
    ) -> Result<Vec<HackableTarget>> {
        if contest_id.is_empty()
            || contest_id.contains('\0')
            || problem_filter.is_some_and(|p| p.contains('\0'))
        {
            return Err(ContestAdvancedError::NotFound.into());
        }
        let Some(crow) = self.client.query_opt(
            "SELECT organizer_id, starts_at, ends_at, format, unfrozen, allow_hacks,
                    floor(extract(epoch FROM statement_timestamp()))::bigint AS now_ts,
                    EXISTS (
                        SELECT 1 FROM public.codenexus_v2_active_contest_registrations
                        WHERE contest_id = $1 AND learner_id = $2
                    ) AS registered, freeze_at
             FROM public.codenexus_v2_contests
             WHERE contest_id = $1",
            &[&contest_id, &viewer.id()],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let organizer_id: String = crow.get(0);
        let starts_at: i64 = crow.get(1);
        let ends_at: i64 = crow.get(2);
        let format: String = crow.get(3);
        let unfrozen: bool = crow.get(4);
        let allow_hacks: bool = crow.get(5);
        let now_ts: i64 = crow.get(6);
        let registered: bool = crow.get(7);
        let is_organizer = viewer.role() == Role::Teacher && organizer_id == viewer.id();
        if !is_organizer && !registered {
            return Err(ContestAdvancedError::Forbidden.into());
        }
        if !allow_hacks {
            return Err(ContestAdvancedError::Conflict("hacks_disabled").into());
        }
        if now_ts < starts_at {
            return Err(ContestAdvancedError::Conflict("contest_not_started").into());
        }
        check_results_visible(is_organizer, &format, unfrozen, crow.get(8), now_ts)?;

        // Determine viewer's team (if any) so they don't target their own team's code.
        let my_team: Option<String> = self
            .client
            .query_opt(
                "SELECT team_id FROM public.codenexus_v2_contest_team_members
                 WHERE contest_id = $1 AND learner_id = $2",
                &[&contest_id, &viewer.id()],
            )?
            .map(|r| r.get(0));

        // During the contest, non-organizers can only inspect/hack problems they (or their team) already solved.
        let solved_problems: Vec<String> = if is_organizer || now_ts >= ends_at {
            self.client
                .query(
                    "SELECT problem_id FROM public.codenexus_v2_contest_problems WHERE contest_id = $1",
                    &[&contest_id],
                )?
                .into_iter()
                .map(|r| r.get(0))
                .collect()
        } else {
            self.client
                .query(
                    "SELECT DISTINCT s.problem_id
                     FROM public.codenexus_v2_submissions s
                     JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                     WHERE s.contest_id = $1 AND s.contest_official
                       AND t.result = '\"accepted\"'::jsonb
                       AND (s.learner_id = $2 OR ($3::text IS NOT NULL AND s.team_id = $3))",
                    &[&contest_id, &viewer.id(), &my_team],
                )?
                .into_iter()
                .map(|r| r.get(0))
                .collect()
        };
        if solved_problems.is_empty() {
            return Ok(Vec::new());
        }

        let rows = self.client.query(
            "SELECT DISTINCT ON (s.problem_id, COALESCE(s.team_id, s.learner_id))
                    s.id, s.problem_id, COALESCE(s.judge_revision, s.revision) AS revision,
                    s.learner_id, s.team_id, s.language, s.received_at, s.source
             FROM public.codenexus_v2_submissions s
             JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
             WHERE s.contest_id = $1
               AND s.contest_official
               AND t.result = '\"accepted\"'::jsonb
               AND s.problem_id = ANY($2)
               AND ($3::text IS NULL OR s.problem_id = $3)
               AND ($4 OR (s.learner_id <> $5 AND ($6::text IS NULL OR s.team_id IS DISTINCT FROM $6)))
             ORDER BY s.problem_id, COALESCE(s.team_id, s.learner_id),
                      s.contest_received_at_us DESC, s.id COLLATE \"C\" DESC
             LIMIT 100",
            &[
                &contest_id,
                &solved_problems,
                &problem_filter,
                &is_organizer,
                &viewer.id(),
                &my_team,
            ],
        )?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let source_bytes: Vec<u8> = row.get(7);
            out.push(HackableTarget {
                submission_id: row.get(0),
                problem_id: row.get(1),
                revision: row.get(2),
                learner_id: row.get(3),
                team_id: row.get(4),
                language: row.get(5),
                received_at: row.get(6),
                source: String::from_utf8_lossy(&source_bytes).into_owned(),
            });
        }
        Ok(out)
    }

    pub fn submit_contest_hack(
        &mut self,
        actor: &Principal,
        contest_id: &str,
        target_submission_id: &str,
        hack_input: &str,
    ) -> Result<ContestHackRecord> {
        if contest_id.is_empty()
            || contest_id.contains('\0')
            || target_submission_id.is_empty()
            || target_submission_id.contains('\0')
        {
            return Err(ContestAdvancedError::NotFound.into());
        }
        if hack_input.is_empty()
            || hack_input.len() > MAX_HACK_INPUT_BYTES
            || hack_input.contains('\0')
        {
            return Err(ContestAdvancedError::InvalidInput("invalid_hack_input").into());
        }
        let mut tx = self.client.transaction()?;
        let Some(crow) = tx.query_opt(
            "SELECT organizer_id, starts_at, ends_at, format, unfrozen, allow_hacks,
                    floor(extract(epoch FROM statement_timestamp()))::bigint AS now_ts,
                    EXISTS (
                        SELECT 1 FROM public.codenexus_v2_active_contest_registrations
                        WHERE contest_id = $1 AND learner_id = $2
                    ) AS registered, freeze_at
             FROM public.codenexus_v2_contests
             WHERE contest_id = $1",
            &[&contest_id, &actor.id()],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let organizer_id: String = crow.get(0);
        let starts_at: i64 = crow.get(1);
        let ends_at: i64 = crow.get(2);
        let format: String = crow.get(3);
        let unfrozen: bool = crow.get(4);
        let allow_hacks: bool = crow.get(5);
        let now_ts: i64 = crow.get(6);
        let registered: bool = crow.get(7);
        let is_organizer = actor.role() == Role::Teacher && organizer_id == actor.id();

        if !is_organizer && !registered {
            return Err(ContestAdvancedError::Forbidden.into());
        }
        if !allow_hacks {
            return Err(ContestAdvancedError::Conflict("hacks_disabled").into());
        }
        if now_ts < starts_at {
            return Err(ContestAdvancedError::Conflict("contest_not_started").into());
        }
        check_results_visible(is_organizer, &format, unfrozen, crow.get(8), now_ts)?;

        let Some(srow) = tx.query_opt(
            "SELECT s.problem_id, COALESCE(s.judge_revision, s.revision) AS revision,
                    s.learner_id, s.team_id, t.result
             FROM public.codenexus_v2_submissions s
             JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
             WHERE s.id = $1 AND s.contest_id = $2 AND s.contest_official",
            &[&target_submission_id, &contest_id],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let problem_id: String = srow.get(0);
        let revision: String = srow.get(1);
        let target_learner_id: String = srow.get(2);
        let target_team_id: Option<String> = srow.get(3);
        let target_result: Option<Value> = srow.get(4);
        if target_result.as_ref().and_then(Value::as_str) != Some("accepted") {
            return Err(ContestAdvancedError::Conflict("target_not_accepted").into());
        }

        let my_team: Option<String> = tx
            .query_opt(
                "SELECT team_id FROM public.codenexus_v2_contest_team_members
                 WHERE contest_id = $1 AND learner_id = $2",
                &[&contest_id, &actor.id()],
            )?
            .map(|r| r.get(0));
        if !is_organizer
            && (target_learner_id == actor.id() || (my_team.is_some() && my_team == target_team_id))
        {
            return Err(ContestAdvancedError::InvalidInput("cannot_hack_own_submission").into());
        }

        if !is_organizer && now_ts < ends_at {
            let solved: bool = tx
                .query_one(
                    "SELECT EXISTS (
                         SELECT 1
                         FROM public.codenexus_v2_submissions s
                         JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                         WHERE s.contest_id = $1 AND s.problem_id = $2
                           AND s.contest_official AND t.result = '\"accepted\"'::jsonb
                           AND (s.learner_id = $3 OR ($4::text IS NOT NULL AND s.team_id = $4))
                     )",
                    &[&contest_id, &problem_id, &actor.id(), &my_team],
                )?
                .get(0);
            if !solved {
                return Err(ContestAdvancedError::Forbidden.into());
            }
        }

        // Ensure a reference solution exists so the worker can deterministically validate hack input.
        let has_ref: bool = tx
            .query_one(
                "SELECT EXISTS (
                     SELECT 1 FROM public.codenexus_v2_problem_references
                     WHERE problem_id = $1 AND revision = $2
                 )",
                &[&problem_id, &revision],
            )?
            .get(0);
        if !has_ref {
            return Err(ContestAdvancedError::InvalidInput("no_reference_solution").into());
        }

        crate::runtime::store::lock_account_writes(&mut tx, actor.id())?;
        let recent = tx.query_one(
            "SELECT count(*) FILTER (WHERE created_at > $3 - 60::bigint),
                    bool_or(status IN ('queued', 'running') AND target_submission_id = $4 AND hack_input = $5)
             FROM public.codenexus_v2_contest_hacks
             WHERE contest_id = $1 AND hacker_id = $2
               AND (created_at > $3 - 60::bigint OR status IN ('queued', 'running'))",
            &[&contest_id, &actor.id(), &now_ts, &target_submission_id, &hack_input.as_bytes()],
        )?;
        if recent.get::<_, Option<bool>>(1) == Some(true) {
            return Err(ContestAdvancedError::Conflict("hack_already_pending").into());
        }
        if recent.get::<_, i64>(0) >= 10 {
            return Err(ContestAdvancedError::Conflict("hack_rate_limited").into());
        }
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_contest_hacks
                 (contest_id, problem_id, revision, hacker_id, target_submission_id,
                  target_learner_id, hack_input, status, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'queued', $8)
             RETURNING id, created_at",
            &[
                &contest_id,
                &problem_id,
                &revision,
                &actor.id(),
                &target_submission_id,
                &target_learner_id,
                &hack_input.as_bytes(),
                &now_ts,
            ],
        )?;
        let hack_id: i64 = row.get(0);
        let created_at: i64 = row.get(1);
        tx.commit()?;
        Ok(ContestHackRecord {
            id: hack_id,
            contest_id: contest_id.to_owned(),
            problem_id,
            revision,
            hacker_id: actor.id().to_owned(),
            target_submission_id: target_submission_id.to_owned(),
            target_learner_id,
            status: "queued".to_owned(),
            verdict: None,
            detail: String::new(),
            appended_to_tests: false,
            hack_input_preview: Some(hack_input.chars().take(240).collect()),
            created_at,
            judged_at: None,
        })
    }

    /// Worker entry point: claim one pending hack job for sandbox execution.
    pub fn claim_hack(&mut self, lease_secs: i32) -> Result<Option<HackClaim>> {
        if lease_secs <= 0 {
            return Err("lease duration must be positive".into());
        }
        let mut tx = self.client.transaction()?;
        let Some(row) = tx.query_opt(
            "WITH next_hack AS (
                 SELECT id FROM public.codenexus_v2_contest_hacks
                 WHERE status = 'queued'
                    OR (status = 'running' AND (lease_until IS NULL OR lease_until <= statement_timestamp()))
                 ORDER BY created_at ASC, id ASC
                 LIMIT 1 FOR UPDATE SKIP LOCKED
             )
             UPDATE public.codenexus_v2_contest_hacks h
             SET status = 'running',
                 lease_until = clock_timestamp() + $1::integer * INTERVAL '1 second'
             FROM next_hack
             WHERE h.id = next_hack.id
             RETURNING h.id, h.contest_id, h.problem_id, h.revision, h.hacker_id,
                       h.target_submission_id, h.target_learner_id, h.hack_input, h.lease_until",
            &[&lease_secs],
        )?
        else {
            tx.commit()?;
            return Ok(None);
        };
        let hack_id: i64 = row.get(0);
        let contest_id: String = row.get(1);
        let problem_id: String = row.get(2);
        let revision: String = row.get(3);
        let hacker_id: String = row.get(4);
        let target_submission_id: String = row.get(5);
        let target_learner_id: String = row.get(6);
        let hack_input_bytes: Vec<u8> = row.get(7);

        let detail_row = tx.query_one(
            "SELECT s.language, s.source, v.time_limit_ms, v.memory_limit_mib, v.checker_source,
                    (SELECT r.reference_solutions
                     FROM public.codenexus_v2_problem_references r
                     WHERE r.problem_id = $2 AND r.revision = $3) AS reference_solutions,
                    CASE WHEN v.io_mode = 'file' THEN v.io_filename END AS io_filename, v.time_policy
             FROM public.codenexus_v2_submissions s
             JOIN public.codenexus_v2_problem_versions v
               ON v.problem_id = $2 AND v.revision = $3
             WHERE s.id = $1",
            &[&target_submission_id, &problem_id, &revision],
        )?;
        let lang_str: String = detail_row.get(0);
        let target_language =
            Language::from_id(&lang_str).ok_or("unknown target submission language")?;
        let target_source = String::from_utf8(detail_row.get::<_, Vec<u8>>(1))?;
        let limits = limits_from_row(&detail_row)?;
        let checker_source: Option<String> = detail_row.get(4);
        let refs_val: Option<Value> = detail_row.get(5);
        let references: Vec<SavedReference> = match refs_val {
            Some(v) => serde_json::from_value(v)?,
            None => Vec::new(),
        };
        tx.commit()?;
        Ok(Some(HackClaim {
            lease_until: row.get(8),
            hack_id,
            contest_id,
            problem_id,
            revision,
            hacker_id,
            target_submission_id,
            target_learner_id,
            target_language,
            target_source,
            hack_input: String::from_utf8_lossy(&hack_input_bytes).into_owned(),
            references,
            io_filename: detail_row.get("io_filename"),
            checker_source,
            limits,
        }))
    }

    /// Worker entry point: finalize hack verdict; if succeeded, append validated testcase to
    /// contest hack cases, requeue target submission, and notify both participants.
    pub fn finish_hack(
        &mut self,
        claim: &HackClaim,
        status: &str,
        verdict: Option<RunResult>,
        expected_output: Option<&str>,
        detail: &str,
    ) -> Result<()> {
        let mut tx = self.client.transaction()?;
        let now_ts = now_epoch(&mut tx)?;
        if tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_contest_hacks
             WHERE id = $1 AND status = 'running' AND lease_until = $2 FOR UPDATE",
                &[&claim.hack_id, &claim.lease_until],
            )?
            .is_none()
        {
            return Ok(());
        }
        let verdict_str = verdict
            .map(serde_json::to_value)
            .transpose()?
            .and_then(|v| v.as_str().map(str::to_owned));
        let mut appended = false;

        if status == "succeeded" {
            if let Some(expected) = expected_output {
                tx.execute(
                    "SELECT pg_advisory_xact_lock(
                         hashtextextended('codenexus_hack_cases:' || $1 || ':' || $2 || ':' || $3, 0)
                     )",
                    &[&claim.contest_id, &claim.problem_id, &claim.revision],
                )?;
                tx.query_one(
                    "SELECT 1 FROM public.codenexus_v2_contest_problems
                     WHERE contest_id = $1 AND problem_id = $2 AND revision = $3",
                    &[&claim.contest_id, &claim.problem_id, &claim.revision],
                )?;
                let next_idx: i32 = tx
                    .query_one(
                        "SELECT COALESCE(MAX(case_index) + 1, 0)
                         FROM public.codenexus_v2_contest_hack_cases
                         WHERE contest_id = $1 AND problem_id = $2 AND revision = $3",
                        &[&claim.contest_id, &claim.problem_id, &claim.revision],
                    )?
                    .get(0);
                let payload = serde_json::to_value(TestCase {
                    input: claim.hack_input.clone(),
                    expected: expected.to_owned(),
                })?;
                let inserted = tx.execute(
                    "INSERT INTO public.codenexus_v2_contest_hack_cases
                         (contest_id, problem_id, revision, hack_id, case_index, payload, created_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7)
                     ON CONFLICT (hack_id) DO NOTHING",
                    &[
                        &claim.contest_id,
                        &claim.problem_id,
                        &claim.revision,
                        &claim.hack_id,
                        &next_idx,
                        &payload,
                        &now_ts,
                    ],
                )?;
                appended = inserted > 0;
                // Requeue the hacked submission immediately so it reflects the new hack case.
                let _ = requeue_submission_tx(&mut tx, &claim.target_submission_id)?;
            }
        }

        let expected_bytes = expected_output.map(str::as_bytes);
        tx.execute(
            "UPDATE public.codenexus_v2_contest_hacks
             SET status = $2,
                 verdict = $3,
                 expected_output = $4,
                 detail = $5,
                 appended_to_tests = $6,
                 lease_until = NULL,
                 judged_at = $7
             WHERE id = $1",
            &[
                &claim.hack_id,
                &status,
                &verdict_str,
                &expected_bytes,
                &detail,
                &appended,
                &now_ts,
            ],
        )?;

        if status == "succeeded" {
            let _ = enqueue_notification_tx(
                &mut tx,
                &claim.hacker_id,
                "contest_hack",
                &format!("Hack 成功：{}", claim.problem_id),
                &format!(
                    "你在竞赛 {} 中针对提交 {} 的反例验证成功，已自动加入补测集。",
                    claim.contest_id, claim.target_submission_id
                ),
                &format!("#view=contest-room&contest={}&ctab=hacks", claim.contest_id),
            );
            if claim.target_learner_id != claim.hacker_id {
                let _ = enqueue_notification_tx(
                    &mut tx,
                    &claim.target_learner_id,
                    "contest_hack",
                    &format!("提交被 Hack：{}", claim.problem_id),
                    &format!(
                        "你在竞赛 {} 的提交 {} 未通过反例校验，系统已触发重判。",
                        claim.contest_id, claim.target_submission_id
                    ),
                    &format!("#view=contest-room&contest={}&ctab=hacks", claim.contest_id),
                );
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Organizer one-click System Test / Contest Rejudge (re-runs official submissions
    /// against base cases plus all appended hack cases).
    pub fn rejudge_contest_submissions(
        &mut self,
        actor: &Principal,
        contest_id: &str,
        problem_id: Option<&str>,
        submission_id: Option<&str>,
    ) -> Result<ContestRejudgeResult> {
        if actor.role() != Role::Teacher {
            return Err(ContestAdvancedError::Forbidden.into());
        }
        if contest_id.is_empty()
            || contest_id.contains('\0')
            || problem_id.is_some_and(|p| p.contains('\0'))
            || submission_id.is_some_and(|s| s.contains('\0'))
        {
            return Err(ContestAdvancedError::NotFound.into());
        }
        let mut tx = self.client.transaction()?;
        let Some(organizer_id) = tx
            .query_opt(
                "SELECT organizer_id FROM public.codenexus_v2_contests WHERE contest_id = $1 FOR SHARE",
                &[&contest_id],
            )?
            .map(|r| r.get::<_, String>(0))
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        if organizer_id != actor.id() {
            return Err(ContestAdvancedError::NotFound.into());
        }

        let target_ids: Vec<String> = tx
            .query(
                "SELECT id FROM public.codenexus_v2_submissions
                 WHERE contest_id = $1
                   AND contest_official
                   AND ($2::text IS NULL OR problem_id = $2)
                   AND ($3::text IS NULL OR id = $3)
                 ORDER BY id COLLATE \"C\"",
                &[&contest_id, &problem_id, &submission_id],
            )?
            .into_iter()
            .map(|r| r.get(0))
            .collect();

        let mut requeued = 0usize;
        for sid in &target_ids {
            if requeue_submission_tx(&mut tx, sid)? {
                requeued += 1;
            }
        }
        let hack_cases_active: i64 = tx
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_contest_hack_cases
                 WHERE contest_id = $1 AND ($2::text IS NULL OR problem_id = $2)",
                &[&contest_id, &problem_id],
            )?
            .get(0);
        tx.execute(
            "UPDATE public.codenexus_v2_contests
             SET standings_revision = standings_revision + 1
             WHERE contest_id = $1",
            &[&contest_id],
        )?;
        tx.commit()?;
        Ok(ContestRejudgeResult {
            contest_id: contest_id.to_owned(),
            requeued,
            hack_cases_active: usize::try_from(hack_cases_active).unwrap_or(0),
        })
    }
}
