use serde::{Deserialize, Serialize};

use super::{score, Principal, Result, RunResult, Store};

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
        let count = i64::from(limit) + 1;
        let mut params: Vec<&(dyn postgres::types::ToSql + Sync)> = vec![&owner, &count];
        let mut filters = String::new();
        if let Some((ref class_id, ref assignment_id)) = assignment {
            params.extend_from_slice(&[class_id, assignment_id]);
            filters.push_str(" AND s.class_id=$3 AND s.assignment_id=$4");
        }
        if let Some(cursor) = before {
            let at = params.len() + 1;
            let id = at + 1;
            filters.push_str(&format!(
                " AND (s.received_at, s.id COLLATE \"C\") < (${at}, ${id})"
            ));
            params.extend_from_slice(&[&cursor.received_at, &cursor.submission_id]);
        }
        let sql = format!("SELECT s.id, s.received_at, s.problem_id, s.revision, s.language,
             CASE WHEN s.contest_id IS NOT NULL THEN 'contest' WHEN s.class_id IS NOT NULL THEN 'assignment' ELSE 'public' END,
             CASE WHEN t.result IS NOT NULL THEN 'finished' WHEN t.lease_until > statement_timestamp() THEN 'running' ELSE 'queued' END, t.result, t.partial_score
             FROM (SELECT id, received_at, problem_id, revision, language, contest_id, class_id
                   FROM public.codenexus_v2_submissions s WHERE learner_id = $1 {filters}
                   ORDER BY received_at DESC, id COLLATE \"C\" DESC LIMIT $2) s
             JOIN LATERAL (SELECT result, lease_until, partial_score FROM public.codenexus_v2_tasks WHERE s.language='python3' AND submission_id=s.id
                           UNION ALL SELECT result, lease_until, partial_score FROM public.codenexus_v2_cpp_tasks WHERE s.language='cpp' AND submission_id=s.id) t ON true
             ORDER BY s.received_at DESC, s.id COLLATE \"C\" DESC");
        let rows = self.client.query(&sql, &params)?;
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
}
