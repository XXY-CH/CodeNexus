use serde::{Deserialize, Serialize};

use super::{OperationScope, Principal, Result, RunResult, StmtKey, Store};
use crate::identity::Role;

const OWN_JUDGE_DETAILS_SQL: &str = "SELECT d.details
 FROM public.codenexus_v2_submissions s
 JOIN LATERAL (
     SELECT attempt, result FROM public.codenexus_v2_tasks
     WHERE s.language='python3' AND submission_id=s.id
     UNION ALL
     SELECT attempt, result FROM public.codenexus_v2_cpp_tasks
     WHERE s.language<>'python3' AND submission_id=s.id
     LIMIT 1
 ) t ON true
 JOIN public.codenexus_v2_judge_details d ON d.submission_id=s.id AND d.attempt=t.attempt
 LEFT JOIN public.codenexus_v2_contests c ON c.contest_id=s.contest_id
 WHERE s.id=$1 AND s.learner_id=$2 AND t.result IS NOT NULL
   AND (s.contest_id IS NULL OR (extract(epoch from statement_timestamp()) >= c.ends_at
        AND (c.freeze_at IS NULL OR c.unfrozen)
        AND (c.format <> 'OI' OR c.unfrozen)))";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseState {
    Judged,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgeCaseRecord {
    pub case_index: usize,
    pub group_index: usize,
    pub state: CaseState,
    pub verdict: Option<RunResult>,
    pub elapsed_ms: Option<u32>,
    #[serde(default)]
    pub learner_wall_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_time_us: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judged_cpu_time_us: Option<u64>,
    pub peak_memory_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgeGroupRecord {
    pub group_index: usize,
    pub possible_basis_points: u16,
    pub earned_basis_points: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgeAttemptDetails {
    pub attempt: i64,
    pub revision: String,
    pub verdict: RunResult,
    pub score_basis_points: Option<u16>,
    pub groups: Vec<JudgeGroupRecord>,
    pub cases: Vec<JudgeCaseRecord>,
}

impl Store {
    pub fn own_judge_details(
        &mut self,
        principal: &Principal,
        id: &str,
    ) -> Result<Option<JudgeAttemptDetails>> {
        if id.is_empty() || id.contains('\0') {
            return Ok(None);
        }
        let stmt = self.prepare_cached(StmtKey::OwnJudgeDetails, OWN_JUDGE_DETAILS_SQL)?;
        self.client
            .query_opt(&stmt, &[&id, &principal.id()])?
            .map(|row| serde_json::from_value(row.get(0)).map_err(Into::into))
            .transpose()
    }

    pub fn contest_judge_history(
        &mut self,
        principal: &Principal,
        contest_id: &str,
        id: &str,
    ) -> Result<Vec<JudgeAttemptDetails>> {
        if principal.role() != Role::Teacher || contest_id.contains('\0') || id.contains('\0') {
            return Ok(Vec::new());
        }
        let rows = self.client.query(
            "SELECT d.details FROM public.codenexus_v2_judge_details d
             JOIN public.codenexus_v2_submissions s ON s.id=d.submission_id
             JOIN public.codenexus_v2_contests c ON c.contest_id=s.contest_id
             WHERE s.id=$1 AND c.contest_id=$2 AND c.organizer_id=$3
             ORDER BY d.attempt DESC",
            &[&id, &contest_id, &principal.id()],
        )?;
        decode_history(rows)
    }

    pub fn assignment_judge_history(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: &str,
        id: &str,
    ) -> Result<Vec<JudgeAttemptDetails>> {
        if principal.role() != Role::Teacher
            || class_id.contains('\0')
            || assignment_id.contains('\0')
            || id.contains('\0')
        {
            return Ok(Vec::new());
        }
        let rows = self.client.query(
            "SELECT d.details FROM public.codenexus_v2_judge_details d
             JOIN public.codenexus_v2_submissions s ON s.id=d.submission_id
             JOIN public.codenexus_v2_core_proj_assignments a USING(class_id,assignment_id)
             WHERE s.id=$1 AND a.class_id=$2 AND a.assignment_id=$3
               AND $4=ANY(a.teachers) AND s.learner_id=ANY(a.students)
             ORDER BY d.attempt DESC",
            &[&id, &class_id, &assignment_id, &principal.id()],
        )?;
        decode_history(rows)
    }

    pub fn operational_judge_history(
        &mut self,
        principal: &Principal,
        scope: OperationScope<'_>,
        id: &str,
    ) -> Result<Vec<JudgeAttemptDetails>> {
        let mut tx = self.client.transaction()?;
        let prefix = super::operations::authorize(&mut tx, principal, scope)?;
        if id.is_empty() || id.contains('\0') {
            tx.commit()?;
            return Ok(Vec::new());
        }
        let rows = tx.query(
            "SELECT d.details FROM public.codenexus_v2_judge_details d
             JOIN public.codenexus_v2_submissions s ON s.id=d.submission_id
             WHERE s.id=$1 AND ($2::text IS NULL OR starts_with(s.class_id,$2))
             ORDER BY d.attempt DESC",
            &[&id, &prefix],
        )?;
        tx.commit()?;
        decode_history(rows)
    }
}

fn decode_history(rows: Vec<postgres::Row>) -> Result<Vec<JudgeAttemptDetails>> {
    rows.into_iter()
        .map(|row| serde_json::from_value(row.get(0)).map_err(Into::into))
        .collect()
}
