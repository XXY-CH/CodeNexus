use serde::Serialize;

use super::{operations::OperationError, Principal, Result, Store};
use crate::identity::Role;

#[derive(Debug, Clone, Serialize)]
pub struct SiteAnnouncement {
    pub id: i64,
    pub title: String,
    pub body: String,
    pub severity: String,
    pub active: bool,
    pub created_by: String,
    pub created_at: i64,
}

fn require_site_operator(tx: &mut postgres::Transaction<'_>, actor: &Principal) -> Result<()> {
    if actor.role() != Role::Teacher {
        return Err(OperationError::Forbidden.into());
    }
    let ok = tx
        .query_opt(
            "SELECT 1 FROM public.codenexus_v2_site_operators WHERE teacher_id = $1",
            &[&actor.id()],
        )?
        .is_some();
    if !ok {
        return Err(OperationError::Forbidden.into());
    }
    Ok(())
}

fn decode_row(row: &postgres::Row) -> SiteAnnouncement {
    SiteAnnouncement {
        id: row.get(0),
        title: row.get(1),
        body: row.get(2),
        severity: row.get(3),
        active: row.get(4),
        created_by: row.get(5),
        created_at: row.get(6),
    }
}

impl Store {
    pub fn list_active_announcements(&mut self) -> Result<Vec<SiteAnnouncement>> {
        let rows = self.client.query(
            "SELECT id, title, body, severity, active, created_by, created_at
             FROM public.codenexus_v2_announcements
             WHERE active = true AND scope_kind = 'site'
             ORDER BY created_at DESC, id DESC
             LIMIT 10",
            &[],
        )?;
        Ok(rows.iter().map(decode_row).collect())
    }

    pub fn list_all_announcements(
        &mut self,
        operator: &Principal,
    ) -> Result<Vec<SiteAnnouncement>> {
        let mut tx = self.client.transaction()?;
        require_site_operator(&mut tx, operator)?;
        let rows = tx.query(
            "SELECT id, title, body, severity, active, created_by, created_at
             FROM public.codenexus_v2_announcements
             WHERE scope_kind = 'site'
             ORDER BY active DESC, created_at DESC, id DESC
             LIMIT 50",
            &[],
        )?;
        tx.commit()?;
        Ok(rows.iter().map(decode_row).collect())
    }

    pub fn create_announcement(
        &mut self,
        operator: &Principal,
        title: &str,
        body: &str,
        severity: &str,
    ) -> Result<SiteAnnouncement> {
        let title = title.trim();
        let body = body.trim();
        if title.is_empty()
            || title.len() > 160
            || title.contains('\0')
            || body.is_empty()
            || body.len() > 2000
            || body.contains('\0')
            || !matches!(severity, "info" | "warning" | "maintenance")
        {
            return Err(OperationError::InvalidInput("invalid_announcement").into());
        }
        let mut tx = self.client.transaction()?;
        require_site_operator(&mut tx, operator)?;
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_announcements (title, body, severity, active, created_by, created_at)
             VALUES ($1, $2, $3, true, $4, floor(extract(epoch FROM statement_timestamp()))::bigint)
             RETURNING id, title, body, severity, active, created_by, created_at",
            &[&title, &body, &severity, &operator.id()],
        )?;
        tx.commit()?;
        Ok(decode_row(&row))
    }

    pub fn deactivate_announcement(&mut self, operator: &Principal, id: i64) -> Result<bool> {
        let mut tx = self.client.transaction()?;
        require_site_operator(&mut tx, operator)?;
        let updated = tx.execute(
            "UPDATE public.codenexus_v2_announcements SET active = false WHERE id = $1 AND active = true",
            &[&id],
        )?;
        tx.commit()?;
        Ok(updated == 1)
    }
}
