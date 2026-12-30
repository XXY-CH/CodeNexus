use serde::Serialize;

use super::{Result, Store};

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
    /// Read-only site-wide active announcements (writes live exclusively in `codenexus-community`).
    pub fn list_active_announcements(&mut self) -> Result<Vec<SiteAnnouncement>> {
        let rows = self.client.query(
            "SELECT id, title, body, severity, active, created_by, created_at
             FROM public.codenexus_v2_core_proj_announcements
             WHERE active = true AND scope_kind = 'site'
             ORDER BY created_at DESC, id DESC
             LIMIT 10",
            &[],
        )?;
        Ok(rows.iter().map(decode_row).collect())
    }
}
