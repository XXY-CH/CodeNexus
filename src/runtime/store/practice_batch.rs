use super::{accounts::digest, PracticeReceipt, Result, StmtKey, Store};

pub const MAX_PRACTICE_BATCH: usize = 64;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PracticeInput {
    pub problem_id: String,
    pub revision: String,
    pub request_id: String,
    pub language: String,
    pub source: String,
}

// A second statement sees rows committed by another writer during ON CONFLICT.
const REPLAY: &str = "SELECT CASE WHEN s.id IS NULL THEN NULL ELSE
    s.learner_id=r.owner AND s.problem_id=r.problem AND s.revision=r.revision AND s.language=r.lang
    AND s.source=r.source AND s.class_id IS NULL AND s.contest_id IS NULL END
    FROM unnest($1::text[],$2::text[],$3::text[],$4::text[],$5::text[],$6::bytea[])
        WITH ORDINALITY AS r(id,owner,problem,revision,lang,source,ord)
    LEFT JOIN public.codenexus_v2_submissions s ON s.id=r.id ORDER BY r.ord";

impl Store {
    /// Each item receives its own receipt. None means the session was inactive.
    pub fn submit_practice_batch(
        &mut self,
        requests: &[(&str, &PracticeInput)],
    ) -> Result<Vec<Option<PracticeReceipt>>> {
        if requests.len() > MAX_PRACTICE_BATCH {
            return Err("practice batch too large".into());
        }
        if requests.is_empty() {
            return Ok(Vec::new());
        }
        let mut tokens = Vec::new();
        let mut keys = Vec::new();
        let mut problems = Vec::new();
        let mut revisions = Vec::new();
        let mut languages = Vec::new();
        let mut sources = Vec::new();
        for (token, r) in requests {
            let valid = matches!(r.language.as_str(), "cpp" | "python3")
                && super::practice::valid_input(
                    &r.problem_id,
                    &r.revision,
                    &r.request_id,
                    &r.source,
                );
            tokens.push(digest(token));
            keys.push(valid.then_some(r.request_id.as_str()));
            problems.push(valid.then_some(r.problem_id.as_str()));
            revisions.push(valid.then_some(r.revision.as_str()));
            languages.push(valid.then_some(r.language.as_str()));
            sources.push(valid.then_some(r.source.as_bytes()));
        }
        let batch_stmt =
            self.prepare_cached(StmtKey::PracticeBatch, include_str!("practice_batch.sql"))?;
        let rows = self.client.query(
            &batch_stmt,
            &[&tokens, &keys, &problems, &revisions, &languages, &sources],
        )?;
        let mut outcomes = Vec::with_capacity(rows.len());
        let mut positions = Vec::new();
        let mut ids = Vec::new();
        let mut owners = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            let owner: Option<&str> = row.get(0);
            let id: Option<&str> = row.get(1);
            outcomes.push(match (owner, id) {
                (None, _) => None,
                (Some(_), None) => Some(PracticeReceipt::Invalid),
                (Some(_), Some(id)) if row.get(2) => Some(PracticeReceipt::Queued(id.to_owned())),
                (Some(owner), Some(id)) => {
                    positions.push(index);
                    ids.push(id);
                    owners.push(owner);
                    Some(PracticeReceipt::Unpublished)
                }
            });
        }
        if !positions.is_empty() {
            let pending = positions.iter().map(|&i| requests[i].1);
            let problems: Vec<_> = pending.clone().map(|r| r.problem_id.as_str()).collect();
            let revisions: Vec<_> = pending.clone().map(|r| r.revision.as_str()).collect();
            let languages: Vec<_> = pending.clone().map(|r| r.language.as_str()).collect();
            let sources: Vec<_> = pending.map(|r| r.source.as_bytes()).collect();
            let replay_stmt = self.prepare_cached(StmtKey::PracticeReplay, REPLAY)?;
            for ((i, id), row) in positions.into_iter().zip(ids.iter()).zip(self.client.query(
                &replay_stmt,
                &[&ids, &owners, &problems, &revisions, &languages, &sources],
            )?) {
                outcomes[i] = Some(match row.get::<_, Option<bool>>(0) {
                    None if !rows[i].get::<_, bool>(3) => PracticeReceipt::LanguageDisabled,
                    None => PracticeReceipt::Unpublished,
                    Some(false) => PracticeReceipt::Conflict,
                    Some(true) => PracticeReceipt::Queued((*id).to_owned()),
                });
            }
        }
        Ok(outcomes)
    }
}
