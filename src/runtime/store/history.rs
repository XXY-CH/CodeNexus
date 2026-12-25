use serde::{Deserialize, Serialize};

use super::{score, Principal, Result, RunResult, StmtKey, Store};

macro_rules! const_concat_history {
    ($filter:literal) => {
        concat!(
            "SELECT s.id, s.received_at, s.problem_id, s.revision, s.language,
             CASE WHEN s.contest_id IS NOT NULL THEN 'contest' WHEN s.class_id IS NOT NULL THEN 'assignment' ELSE 'public' END,
             CASE WHEN COALESCE(c.format = 'OI' AND NOT c.unfrozen AND s.contest_official, false)
                       AND t.result IS NOT NULL AND t.result <> '\"compilation_error\"'::jsonb
                  THEN 'submitted'
                  WHEN t.result IS NOT NULL THEN 'finished'
                  WHEN t.lease_until > statement_timestamp() THEN 'running'
                  ELSE 'queued' END,
             CASE WHEN COALESCE(c.format = 'OI' AND NOT c.unfrozen AND s.contest_official, false)
                       AND t.result IS NOT NULL AND t.result <> '\"compilation_error\"'::jsonb
                  THEN NULL::jsonb
                  ELSE t.result END,
             CASE WHEN COALESCE(c.format = 'OI' AND NOT c.unfrozen AND s.contest_official, false)
                       AND t.result IS NOT NULL AND t.result <> '\"compilation_error\"'::jsonb
                  THEN NULL::smallint
                  ELSE t.partial_score END,
             s.contest_id
             FROM (SELECT id, received_at, problem_id, revision, language, contest_id, contest_official, class_id
                   FROM public.codenexus_v2_submissions s WHERE learner_id = $1",
            $filter,
            " ORDER BY received_at DESC, id COLLATE \"C\" DESC LIMIT $2) s
             LEFT JOIN public.codenexus_v2_contests c ON c.contest_id = s.contest_id
             JOIN LATERAL (SELECT result, lease_until, partial_score FROM public.codenexus_v2_tasks WHERE s.language='python3' AND submission_id=s.id
                           UNION ALL SELECT result, lease_until, partial_score FROM public.codenexus_v2_cpp_tasks WHERE s.language<>'python3' AND submission_id=s.id) t ON true
             ORDER BY s.received_at DESC, s.id COLLATE \"C\" DESC"
        )
    };
}

const HISTORY_OWN_SQL: &str = const_concat_history!("");
const HISTORY_OWN_BEFORE_SQL: &str =
    const_concat_history!(" AND (s.received_at, s.id COLLATE \"C\") < ($3, $4)");
const HISTORY_ASSIGNMENT_SQL: &str =
    const_concat_history!(" AND s.class_id=$3 AND s.assignment_id=$4");
const HISTORY_ASSIGNMENT_BEFORE_SQL: &str = const_concat_history!(
    " AND s.class_id=$3 AND s.assignment_id=$4 AND (s.received_at, s.id COLLATE \"C\") < ($5, $6)"
);

#[derive(Debug, Deserialize, Serialize)]
pub struct HistoryCursor {
    pub received_at: i64,
    pub submission_id: String,
}

#[derive(Serialize)]
pub struct HistoryEntry {
    pub submission_id: String,
    pub received_at: i64,
    pub problem_id: String,
    pub revision: String,
    pub language: String,
    pub context: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contest_id: Option<String>,
    pub state: String,
    pub result: Option<RunResult>,
    pub score_basis_points: Option<u16>,
}

#[derive(Serialize)]
pub struct HistoryPage {
    pub entries: Vec<HistoryEntry>,
    pub next: Option<HistoryCursor>,
}

impl Store {
    /// A cursor supplies a position, never an identity. Both pages use the same total order.
    pub fn submission_history(
        &mut self,
        principal: &Principal,
        before: Option<&HistoryCursor>,
        limit: u16,
    ) -> Result<HistoryPage> {
        self.learner_history(principal.id(), None, before, limit)
    }

    /// The caller authorizes the learner and, if supplied, the exact assignment.
    pub(super) fn learner_history(
        &mut self,
        owner: &str,
        assignment: Option<(&str, &str)>,
        before: Option<&HistoryCursor>,
        limit: u16,
    ) -> Result<HistoryPage> {
        if !(1..=100).contains(&limit) {
            return Err("history limit must be 1..100".into());
        }
        if before.is_some_and(|c| c.submission_id.contains('\0')) {
            return Err("invalid history cursor".into());
        }
        let count = i64::from(limit) + 1;
        let rows = match (assignment, before) {
            (None, None) => {
                let stmt = self.prepare_cached(StmtKey::HistoryOwn, HISTORY_OWN_SQL)?;
                self.client.query(&stmt, &[&owner, &count])?
            }
            (None, Some(cursor)) => {
                let stmt =
                    self.prepare_cached(StmtKey::HistoryOwnBefore, HISTORY_OWN_BEFORE_SQL)?;
                self.client.query(
                    &stmt,
                    &[&owner, &count, &cursor.received_at, &cursor.submission_id],
                )?
            }
            (Some((class_id, assignment_id)), None) => {
                if class_id.contains('\0') || assignment_id.contains('\0') {
                    return Ok(HistoryPage {
                        entries: Vec::new(),
                        next: None,
                    });
                }
                let stmt =
                    self.prepare_cached(StmtKey::HistoryAssignment, HISTORY_ASSIGNMENT_SQL)?;
                self.client
                    .query(&stmt, &[&owner, &count, &class_id, &assignment_id])?
            }
            (Some((class_id, assignment_id)), Some(cursor)) => {
                if class_id.contains('\0') || assignment_id.contains('\0') {
                    return Ok(HistoryPage {
                        entries: Vec::new(),
                        next: None,
                    });
                }
                let stmt = self.prepare_cached(
                    StmtKey::HistoryAssignmentBefore,
                    HISTORY_ASSIGNMENT_BEFORE_SQL,
                )?;
                self.client.query(
                    &stmt,
                    &[
                        &owner,
                        &count,
                        &class_id,
                        &assignment_id,
                        &cursor.received_at,
                        &cursor.submission_id,
                    ],
                )?
            }
        };
        decode_history_rows(rows, limit)
    }
}

pub(super) fn decode_history_rows(rows: Vec<postgres::Row>, limit: u16) -> Result<HistoryPage> {
    let more = rows.len() > usize::from(limit);
    let mut entries = Vec::with_capacity(rows.len());
    for row in rows.into_iter().take(usize::from(limit)) {
        let result = row
            .try_get::<_, Option<serde_json::Value>>(7)?
            .map(serde_json::from_value)
            .transpose()?;
        entries.push(HistoryEntry {
            submission_id: row.get(0),
            received_at: row.get(1),
            problem_id: row.get(2),
            revision: row.get(3),
            language: row.get(4),
            context: row.get(5),
            contest_id: row
                .try_get::<_, Option<String>>("contest_id")
                .ok()
                .flatten(),
            state: row.get(6),
            result,
            score_basis_points: row
                .try_get::<_, Option<i16>>(8)?
                .map(u16::try_from)
                .transpose()?
                .or_else(|| result.and_then(score)),
        });
    }
    let next = entries.last().filter(|_| more).map(|row| HistoryCursor {
        received_at: row.received_at,
        submission_id: row.submission_id.clone(),
    });
    Ok(HistoryPage { entries, next })
}
