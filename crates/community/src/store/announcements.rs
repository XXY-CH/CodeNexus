use std::collections::BTreeSet;

use codenexus_core::{
    identity::{Principal, Role},
    runtime::{
        store::{my_classes_from_table, OperationError, SiteAnnouncement},
        Result,
    },
};

use super::{
    parse_grade_scope, push_notification_tx, valid_text, CollaborationError, CommunityStore,
    ScopedAnnouncement,
};

fn decode_site_announcement(row: &postgres::Row) -> SiteAnnouncement {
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

fn is_site_operator_for_client(
    client: &mut impl postgres::GenericClient,
    actor: &Principal,
) -> Result<bool> {
    if actor.role() != Role::Teacher {
        return Ok(false);
    }
    Ok(client
        .query_one(
            "SELECT EXISTS (
                 SELECT 1 FROM public.codenexus_v2_community_proj_site_operators op
                 JOIN public.codenexus_v2_community_proj_accounts a ON a.id = op.teacher_id
                 WHERE op.teacher_id = $1 AND a.role = 'teacher' AND a.enabled
             )",
            &[&actor.id()],
        )?
        .get(0))
}

fn require_site_operator(tx: &mut postgres::Transaction<'_>, actor: &Principal) -> Result<()> {
    if !is_site_operator_for_client(tx, actor)? {
        return Err(OperationError::Forbidden.into());
    }
    Ok(())
}

impl CommunityStore {
    // ── Site-wide Operator Announcements ────────────────────────────────────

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
        Ok(rows.iter().map(decode_site_announcement).collect())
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
        Ok(decode_site_announcement(&row))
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

    // ── C2: Scoped Class & Grade Announcements ──────────────────────────────

    pub fn list_scoped_announcements(
        &mut self,
        actor: &Principal,
        include_site: bool,
    ) -> Result<Vec<ScopedAnnouncement>> {
        let my_classes = my_classes_from_table(
            &mut self.client,
            "public.codenexus_v2_community_proj_school_rosters",
            actor,
            None,
        )?;
        let mut class_ids: BTreeSet<String> = BTreeSet::new();
        let mut grade_ids: BTreeSet<String> = BTreeSet::new();
        for c in &my_classes {
            class_ids.insert(c.class_id.clone());
            grade_ids.insert(format!("{}:{}:{}", c.school_id, c.academic_year, c.grade));
        }
        if actor.role() == Role::Teacher {
            let admin_grades = self.client.query(
                "SELECT r.school_id, r.academic_year, r.grade
                 FROM public.codenexus_v2_community_proj_school_rosters r
                 JOIN public.codenexus_v2_community_proj_school_admins a ON a.school_id = r.school_id
                 WHERE a.teacher_id = $1",
                &[&actor.id()],
            )?;
            for row in admin_grades {
                let sid: String = row.get(0);
                let yr: i64 = row.get(1);
                let gr: i16 = row.get(2);
                grade_ids.insert(format!("{sid}:{yr}:{gr}"));
            }
        }
        let class_vec: Vec<String> = class_ids.into_iter().collect();
        let grade_vec: Vec<String> = grade_ids.into_iter().collect();
        let rows = self.client.query(
            "SELECT id, scope_kind, scope_id, title, body, severity, active, created_by, created_at
             FROM public.codenexus_v2_announcements
             WHERE active = true
               AND (
                   ($1::boolean AND scope_kind = 'site')
                   OR (scope_kind = 'class' AND scope_id = ANY($2))
                   OR (scope_kind = 'grade' AND scope_id = ANY($3))
               )
             ORDER BY created_at DESC, id DESC
             LIMIT 50",
            &[&include_site, &class_vec, &grade_vec],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| ScopedAnnouncement {
                id: r.get(0),
                scope_kind: r.get(1),
                scope_id: r.get(2),
                title: r.get(3),
                body: r.get(4),
                severity: r.get(5),
                active: r.get(6),
                created_by: r.get(7),
                created_at: r.get(8),
            })
            .collect())
    }

    pub fn create_scoped_announcement(
        &mut self,
        actor: &Principal,
        scope_kind: &str,
        scope_id: &str,
        title: &str,
        body: &str,
        severity: &str,
    ) -> Result<ScopedAnnouncement> {
        if actor.role() != Role::Teacher {
            return Err(CollaborationError::Forbidden.into());
        }
        let title = title.trim();
        let body = body.trim();
        let scope_id = scope_id.trim();
        if !matches!(scope_kind, "site" | "grade" | "class")
            || !matches!(severity, "info" | "warning" | "maintenance")
            || !valid_text(title, 160, false)
            || !valid_text(body, 2000, false)
            || scope_id.contains('\0')
            || scope_id.len() > 256
        {
            return Err(CollaborationError::InvalidInput("invalid_announcement").into());
        }

        let mut recipients: BTreeSet<String> = BTreeSet::new();
        let normalized_scope_id: String = match scope_kind {
            "site" => {
                if !is_site_operator_for_client(&mut self.client, actor)? {
                    return Err(CollaborationError::Forbidden.into());
                }
                String::new()
            }
            "class" => {
                let my_classes = my_classes_from_table(
                    &mut self.client,
                    "public.codenexus_v2_community_proj_school_rosters",
                    actor,
                    None,
                )?;
                let Some(cls) = my_classes.into_iter().find(|c| c.class_id == scope_id) else {
                    return Err(CollaborationError::Forbidden.into());
                };
                let roster_row = self.client.query_opt(
                    "SELECT classes FROM public.codenexus_v2_community_proj_school_rosters
                     WHERE school_id = $1 AND academic_year = $2 AND grade = $3",
                    &[
                        &cls.school_id,
                        &i64::from(cls.academic_year),
                        &i16::from(cls.grade),
                    ],
                )?;
                let Some(row) = roster_row else {
                    return Err(CollaborationError::Forbidden.into());
                };
                let classes_val: serde_json::Value = row.get(0);
                let mut matched = false;
                if let Ok(rows) =
                    serde_json::from_value::<Vec<(String, Vec<String>, Vec<String>)>>(classes_val)
                {
                    for (label, students, teachers) in rows {
                        if label == cls.label && teachers.iter().any(|t| t == actor.id()) {
                            matched = true;
                            for sid in students {
                                recipients.insert(sid);
                            }
                            break;
                        }
                    }
                }
                if !matched {
                    return Err(CollaborationError::Forbidden.into());
                }
                cls.class_id
            }
            "grade" => {
                let Some((school_id, year, grade)) = parse_grade_scope(scope_id) else {
                    return Err(CollaborationError::InvalidInput("invalid_grade_scope").into());
                };
                let is_admin = self
                    .client
                    .query_opt(
                        "SELECT 1 FROM public.codenexus_v2_community_proj_school_admins
                         WHERE school_id = $1 AND teacher_id = $2",
                        &[&school_id, &actor.id()],
                    )?
                    .is_some();
                if !is_admin {
                    return Err(CollaborationError::Forbidden.into());
                }
                let roster_row = self.client.query_opt(
                    "SELECT classes FROM public.codenexus_v2_community_proj_school_rosters
                     WHERE school_id = $1 AND academic_year = $2 AND grade = $3",
                    &[&school_id, &year, &grade],
                )?;
                let Some(row) = roster_row else {
                    return Err(CollaborationError::NotFound.into());
                };
                let classes_val: serde_json::Value = row.get(0);
                if let Ok(rows) =
                    serde_json::from_value::<Vec<(String, Vec<String>, Vec<String>)>>(classes_val)
                {
                    for (_label, students, teachers) in rows {
                        for id in students.into_iter().chain(teachers) {
                            if id != actor.id() {
                                recipients.insert(id);
                            }
                        }
                    }
                }
                format!("{school_id}:{year}:{grade}")
            }
            _ => unreachable!(),
        };

        let mut tx = self.client.transaction()?;
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_announcements
                 (title, body, severity, active, created_by, created_at, scope_kind, scope_id)
             VALUES ($1, $2, $3, true, $4, floor(extract(epoch FROM statement_timestamp()))::bigint, $5, $6)
             RETURNING id, scope_kind, scope_id, title, body, severity, active, created_by, created_at",
            &[
                &title,
                &body,
                &severity,
                &actor.id(),
                &scope_kind,
                &normalized_scope_id,
            ],
        )?;
        let kind_label = if scope_kind == "grade" {
            "年级公告"
        } else {
            "班级公告"
        };
        let notif_title = format!("{kind_label}：{title}");
        let link = "#view=classroom";
        for uid in recipients {
            push_notification_tx(&mut tx, &uid, "announcement", &notif_title, body, link)?;
        }
        tx.commit()?;
        Ok(ScopedAnnouncement {
            id: row.get(0),
            scope_kind: row.get(1),
            scope_id: row.get(2),
            title: row.get(3),
            body: row.get(4),
            severity: row.get(5),
            active: row.get(6),
            created_by: row.get(7),
            created_at: row.get(8),
        })
    }

    pub fn deactivate_scoped_announcement(&mut self, actor: &Principal, id: i64) -> Result<bool> {
        if actor.role() != Role::Teacher || id <= 0 {
            return Err(CollaborationError::Forbidden.into());
        }
        let existing = self.client.query_opt(
            "SELECT scope_kind, scope_id, created_by
             FROM public.codenexus_v2_announcements
             WHERE id = $1 AND active = true",
            &[&id],
        )?;
        let Some(row) = existing else {
            return Ok(false);
        };
        let scope_kind: String = row.get(0);
        let scope_id: String = row.get(1);
        let created_by: String = row.get(2);

        let is_op = is_site_operator_for_client(&mut self.client, actor)?;

        let allowed = if is_op {
            true
        } else if scope_kind == "class" {
            my_classes_from_table(
                &mut self.client,
                "public.codenexus_v2_community_proj_school_rosters",
                actor,
                None,
            )?
            .iter()
            .any(|c| c.class_id == scope_id)
        } else if scope_kind == "grade" {
            if let Some((school_id, _, _)) = parse_grade_scope(&scope_id) {
                self.client
                    .query_opt(
                        "SELECT 1 FROM public.codenexus_v2_community_proj_school_admins
                         WHERE school_id = $1 AND teacher_id = $2",
                        &[&school_id, &actor.id()],
                    )?
                    .is_some()
            } else {
                false
            }
        } else {
            created_by == actor.id() && is_op
        };
        if !allowed {
            return Err(CollaborationError::Forbidden.into());
        }
        let updated = self.client.execute(
            "UPDATE public.codenexus_v2_announcements SET active = false WHERE id = $1 AND active = true",
            &[&id],
        )?;
        Ok(updated == 1)
    }
}
