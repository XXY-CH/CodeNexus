use super::{Principal, Result, StmtKey, Store};
use serde::Serialize;

const LEGACY_HISTORY_PAGE_SQL: &str =
    "SELECT h.source_id,h.problem_id,h.submitted_at,h.language,h.status,h.source_score
 FROM public.codenexus_v2_legacy_receipts h
 JOIN public.codenexus_v2_visible_catalog c ON c.problem_id=h.problem_id
 WHERE h.owner=$1 AND h.instance=$2 AND ($3::bigint IS NULL OR h.source_id<$3)
 ORDER BY h.source_id DESC LIMIT $4";

/// The source timestamp and score retain the source site's units and meaning.
#[derive(Debug, Serialize)]
pub struct LegacyReceipt {
    pub source_id: i64,
    pub problem_id: String,
    pub submitted_at: String,
    pub language: String,
    pub status: String,
    pub source_score: Option<i32>,
}

#[derive(Serialize)]
pub struct LegacyHistoryPage {
    pub entries: Vec<LegacyReceipt>,
    pub next: Option<i64>,
}

impl Store {
    /// Descending source IDs within one import. Use the last returned ID as `before`.
    pub fn legacy_history(
        &mut self,
        principal: &Principal,
        instance: &str,
        before: Option<i64>,
        limit: u16,
    ) -> Result<Vec<LegacyReceipt>> {
        Ok(self
            .legacy_history_page(principal, instance, before, limit)?
            .entries)
    }

    pub fn legacy_history_page(
        &mut self,
        principal: &Principal,
        instance: &str,
        before: Option<i64>,
        limit: u16,
    ) -> Result<LegacyHistoryPage> {
        if !(1..=100).contains(&limit) {
            return Err("history limit must be 1..100".into());
        }
        if instance.contains('\0') {
            return Ok(LegacyHistoryPage {
                entries: Vec::new(),
                next: None,
            });
        }
        let stmt = self.prepare_cached(StmtKey::LegacyHistoryPage, LEGACY_HISTORY_PAGE_SQL)?;
        let rows = self.client.query(
            &stmt,
            &[&principal.id(), &instance, &before, &(i64::from(limit) + 1)],
        )?;
        let more = rows.len() > usize::from(limit);
        let entries: Vec<_> = rows
            .into_iter()
            .take(usize::from(limit))
            .map(|r| LegacyReceipt {
                source_id: r.get(0),
                problem_id: r.get(1),
                submitted_at: r.get(2),
                language: r.get(3),
                status: r.get(4),
                source_score: r.get(5),
            })
            .collect();
        let next = entries.last().filter(|_| more).map(|row| row.source_id);
        Ok(LegacyHistoryPage { entries, next })
    }
}
