use postgres::types::ToSql;

use super::{accounts::BatchSessionDigests, PracticeReceipt, Result, StmtKey, Store};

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

// Invalid payloads carry a NULL key so they can be authenticated without writing.
macro_rules! practice_batch {
    ($input:literal, $session_join:literal) => {
        concat!(
            r"WITH requests AS MATERIALIZED (
    SELECT r.*, a.id AS owner, public.codenexus_v2_language_enabled(r.lang) AS enabled,
           'practice-' || translate(encode(sha256(convert_to(a.id,'UTF8') || '\x00'::bytea ||
               convert_to(r.key,'UTF8')), 'base64'), '+/=', '-_') AS id
    FROM ",
            $input,
            "\n    ",
            $session_join,
            "\n)",
            include_str!("practice_batch.sql"),
        )
    };
}

const PRACTICE_BATCH: &str = practice_batch!(
    "unnest($1::bytea[], $2::text[], $3::text[], $4::text[], $5::text[], $6::bytea[])
     WITH ORDINALITY AS r(token, key, problem, revision, lang, source, ord)",
    "LEFT JOIN LATERAL (
         SELECT id FROM (
             SELECT a.id FROM public.codenexus_v2_sessions s
             JOIN public.codenexus_v2_accounts a ON a.id=s.account_id AND a.enabled
             WHERE s.token_digest=r.token AND s.expires_at>statement_timestamp()
             UNION ALL
             SELECT a.id FROM public.codenexus_v2_api_keys k
             JOIN public.codenexus_v2_accounts a ON a.id=k.account_id AND a.enabled
             WHERE k.token_digest=r.token
               AND k.revoked_at IS NULL
               AND (k.expires_at IS NULL OR k.expires_at>statement_timestamp())
               AND 'practice:write' = ANY(k.scopes)
         ) matched
         LIMIT 1
     ) a ON true"
);

const PEPPERED_PRACTICE_BATCH: &str = practice_batch!(
    "unnest($1::bytea[], $2::text[], $3::text[], $4::text[], $5::text[], $6::bytea[], $7::bytea[])
     WITH ORDINALITY AS r(token, key, problem, revision, lang, source, legacy_digest, ord)",
    "LEFT JOIN LATERAL (
         SELECT id FROM (
             SELECT a.id FROM public.codenexus_v2_sessions s
             JOIN public.codenexus_v2_accounts a ON a.id=s.account_id AND a.enabled
             WHERE s.token_digest IN (r.token, r.legacy_digest) AND s.expires_at>statement_timestamp()
             UNION ALL
             SELECT a.id FROM public.codenexus_v2_api_keys k
             JOIN public.codenexus_v2_accounts a ON a.id=k.account_id AND a.enabled
             WHERE k.token_digest IN (r.token, r.legacy_digest)
               AND k.revoked_at IS NULL
               AND (k.expires_at IS NULL OR k.expires_at>statement_timestamp())
               AND 'practice:write' = ANY(k.scopes)
         ) matched
         LIMIT 1
     ) a ON true"
);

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
        let mut tokens = BatchSessionDigests::with_capacity(requests.len());
        let mut keys = Vec::new();
        let mut problems = Vec::new();
        let mut revisions = Vec::new();
        let mut languages = Vec::new();
        let mut sources = Vec::new();
        for (token, r) in requests {
            let valid = crate::ide::Language::from_id(r.language.as_str()).is_some()
                && super::practice::valid_input(
                    &r.problem_id,
                    &r.revision,
                    &r.request_id,
                    &r.source,
                );
            tokens.push(token);
            keys.push(valid.then_some(r.request_id.as_str()));
            problems.push(valid.then_some(r.problem_id.as_str()));
            revisions.push(valid.then_some(r.revision.as_str()));
            languages.push(valid.then_some(r.language.as_str()));
            sources.push(valid.then_some(r.source.as_bytes()));
        }
        let legacy = &tokens.legacy;
        let params: [&(dyn ToSql + Sync); 7] = [
            &tokens.primary,
            &keys,
            &problems,
            &revisions,
            &languages,
            &sources,
            legacy,
        ];
        let (sql, params) = if legacy.is_some() {
            (PEPPERED_PRACTICE_BATCH, params.as_slice())
        } else {
            (PRACTICE_BATCH, &params[..6])
        };
        let stmt = self.prepare_cached(StmtKey::PracticeBatch, sql)?;
        let rows = self.client.query(&stmt, params)?;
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
