//! Phase A (A1–A5): Teacher code annotations, assignment revisions, individual deadline
//! extensions, student grade appeals, and tiered class instruction.

use std::collections::{BTreeMap, BTreeSet};

use postgres::GenericClient;
use serde::{Deserialize, Serialize};

use codenexus_core::{
    identity::{Principal, Role},
    runtime::{
        store::{lock_account_writes_tx, MyClass},
        Result,
    },
};

use super::{enqueue_teaching_notification_tx, TeachingStore};

pub const VALID_TIERS: [&str; 3] = ["foundation", "standard", "advanced"];
const MAX_ANNOTATION_BODY_CHARS: usize = 4000;
const MAX_NOTE_CHARS: usize = 2000;
const MAX_LINE_NUMBER: i32 = 100_000;

#[derive(Debug)]
pub enum TeachingWorkflowError {
    Forbidden,
    NotFound,
    InvalidInput(&'static str),
}

impl std::fmt::Display for TeachingWorkflowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Forbidden => f.write_str("forbidden"),
            Self::NotFound => f.write_str("not found"),
            Self::InvalidInput(code) => f.write_str(code),
        }
    }
}

impl std::error::Error for TeachingWorkflowError {}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CodeAnnotation {
    pub id: i64,
    pub class_id: String,
    pub assignment_id: String,
    pub submission_id: String,
    pub line_number: i32,
    pub author_id: String,
    pub body: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssignmentRevisionRecord {
    pub class_id: String,
    pub assignment_id: String,
    pub learner_id: String,
    pub status: String,
    pub teacher_note: String,
    pub revision_submission_id: Option<String>,
    pub requested_by: String,
    pub requested_at: i64,
    pub submitted_at: Option<i64>,
    pub reviewed_by: Option<String>,
    pub reviewed_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssignmentExtensionRecord {
    pub class_id: String,
    pub assignment_id: String,
    pub learner_id: String,
    pub extended_deadline: i64,
    pub reason: String,
    pub granted_by: String,
    pub granted_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GradeAppealRecord {
    pub id: i64,
    pub class_id: String,
    pub assignment_id: String,
    pub learner_id: String,
    pub submission_id: Option<String>,
    pub reason: String,
    pub status: String,
    pub override_score_bp: Option<u16>,
    pub teacher_reply: String,
    pub handled_by: Option<String>,
    pub created_at: i64,
    pub resolved_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LearnerTierEntry {
    pub learner_id: String,
    pub tier: String,
    pub updated_by: Option<String>,
    pub updated_at: Option<i64>,
}

#[derive(Debug, Clone)]
pub enum BatchWorkflowAction {
    RequestRevision {
        teacher_note: String,
    },
    SetExtension {
        extended_deadline: i64,
        reason: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchWorkflowReport {
    pub updated_count: usize,
    pub updated_learners: Vec<String>,
    pub skipped_learners: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AssignmentWorkflowSummary {
    pub class_id: String,
    pub assignment_id: String,
    pub base_deadline: i64,
    pub target_tiers: Option<Vec<String>>,
    pub extensions: Vec<AssignmentExtensionRecord>,
    pub revisions: Vec<AssignmentRevisionRecord>,
    pub appeals: Vec<GradeAppealRecord>,
    pub tiers: BTreeMap<String, String>,
}

pub fn normalize_target_tiers(
    tiers: Option<&[String]>,
) -> std::result::Result<Option<Vec<String>>, TeachingWorkflowError> {
    let Some(raw) = tiers else {
        return Ok(None);
    };
    if raw.is_empty() {
        return Ok(None);
    }
    let mut set = BTreeSet::new();
    for item in raw {
        let norm = item.trim().to_ascii_lowercase();
        if !VALID_TIERS.contains(&norm.as_str()) {
            return Err(TeachingWorkflowError::InvalidInput("invalid_tier"));
        }
        set.insert(norm);
    }
    Ok(Some(set.into_iter().collect()))
}

pub fn filter_students_by_tiers(
    client: &mut impl GenericClient,
    class_id: &str,
    all_students: &[String],
    target_tiers: Option<&[String]>,
) -> Result<Vec<String>> {
    let Some(targets) = target_tiers.filter(|t| !t.is_empty()) else {
        return Ok(all_students.to_vec());
    };
    let rows = client.query(
        "SELECT learner_id, tier FROM public.codenexus_v2_class_tiers WHERE class_id = $1",
        &[&class_id],
    )?;
    let mut tier_map: BTreeMap<String, String> = BTreeMap::new();
    for row in rows {
        tier_map.insert(row.get(0), row.get(1));
    }
    Ok(all_students
        .iter()
        .filter(|sid| {
            let tier = tier_map.get(*sid).map(String::as_str).unwrap_or("standard");
            targets.iter().any(|t| t == tier)
        })
        .cloned()
        .collect())
}

fn valid_id(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.contains('\0')
}

fn valid_text(s: &str, max_chars: usize, allow_empty: bool) -> bool {
    if s.contains('\0') || s.chars().count() > max_chars {
        return false;
    }
    allow_empty || !s.trim().is_empty()
}

fn decode_annotation(row: &postgres::Row) -> CodeAnnotation {
    CodeAnnotation {
        id: row.get(0),
        class_id: row.get(1),
        assignment_id: row.get(2),
        submission_id: row.get(3),
        line_number: row.get(4),
        author_id: row.get(5),
        body: row.get(6),
        created_at: row.get(7),
        updated_at: row.get(8),
    }
}

fn decode_revision(row: &postgres::Row) -> AssignmentRevisionRecord {
    AssignmentRevisionRecord {
        class_id: row.get(0),
        assignment_id: row.get(1),
        learner_id: row.get(2),
        status: row.get(3),
        teacher_note: row.get(4),
        revision_submission_id: row.get(5),
        requested_by: row.get(6),
        requested_at: row.get(7),
        submitted_at: row.get(8),
        reviewed_by: row.get(9),
        reviewed_at: row.get(10),
    }
}

fn decode_extension(row: &postgres::Row) -> AssignmentExtensionRecord {
    AssignmentExtensionRecord {
        class_id: row.get(0),
        assignment_id: row.get(1),
        learner_id: row.get(2),
        extended_deadline: row.get(3),
        reason: row.get(4),
        granted_by: row.get(5),
        granted_at: row.get(6),
    }
}

fn decode_appeal(row: &postgres::Row) -> GradeAppealRecord {
    let raw_bp: Option<i32> = row.get(7);
    GradeAppealRecord {
        id: row.get(0),
        class_id: row.get(1),
        assignment_id: row.get(2),
        learner_id: row.get(3),
        submission_id: row.get(4),
        reason: row.get(5),
        status: row.get(6),
        override_score_bp: raw_bp.and_then(|v| u16::try_from(v).ok()),
        teacher_reply: row.get(8),
        handled_by: row.get(9),
        created_at: row.get(10),
        resolved_at: row.get(11),
    }
}

impl TeachingStore {
    fn resolve_class_for_actor(
        &mut self,
        actor: &Principal,
        class_id: &str,
    ) -> Result<Option<MyClass>> {
        if !valid_id(class_id, 4096) {
            return Ok(None);
        }
        Ok(self
            .my_classes(actor, None)?
            .into_iter()
            .find(|c| c.class_id == class_id))
    }

    pub fn list_code_annotations(
        &mut self,
        actor: &Principal,
        class_id: &str,
        assignment_id: &str,
        submission_id: &str,
    ) -> Result<Option<Vec<CodeAnnotation>>> {
        if !valid_id(class_id, 4096)
            || !valid_id(assignment_id, 4096)
            || !valid_id(submission_id, 256)
        {
            return Ok(None);
        }
        let is_teacher = actor.role() == Role::Teacher;
        let allowed = self
            .client
            .query_opt(
                "SELECT 1
                 FROM public.codenexus_v2_assignments a
                 JOIN public.codenexus_v2_teaching_proj_submissions s
                   ON s.class_id = a.class_id
                  AND s.assignment_id = a.assignment_id
                  AND s.id = $3
                 WHERE a.class_id = $1 AND a.assignment_id = $2
                   AND (($5 AND $4 = ANY(a.teachers))
                        OR (NOT $5 AND $4 = ANY(a.students) AND s.learner_id = $4))",
                &[
                    &class_id,
                    &assignment_id,
                    &submission_id,
                    &actor.id(),
                    &is_teacher,
                ],
            )?
            .is_some();
        if !allowed {
            return Ok(None);
        }
        let rows = self.client.query(
            "SELECT id, class_id, assignment_id, submission_id, line_number, author_id, body, created_at, updated_at
             FROM public.codenexus_v2_code_annotations
             WHERE class_id = $1 AND assignment_id = $2 AND submission_id = $3
             ORDER BY line_number ASC, id ASC LIMIT 200",
            &[&class_id, &assignment_id, &submission_id],
        )?;
        Ok(Some(rows.iter().map(decode_annotation).collect()))
    }

    pub fn create_code_annotation(
        &mut self,
        teacher: &Principal,
        class_id: &str,
        assignment_id: &str,
        submission_id: &str,
        line_number: i32,
        body: &str,
    ) -> Result<CodeAnnotation> {
        if teacher.role() != Role::Teacher {
            return Err(TeachingWorkflowError::Forbidden.into());
        }
        if !valid_id(class_id, 4096)
            || !valid_id(assignment_id, 4096)
            || !valid_id(submission_id, 256)
            || !(1..=MAX_LINE_NUMBER).contains(&line_number)
            || !valid_text(body, MAX_ANNOTATION_BODY_CHARS, false)
        {
            return Err(TeachingWorkflowError::InvalidInput("invalid_annotation").into());
        }
        let mut tx = self.client.transaction()?;
        // Serialize annotation count cap without requiring UPDATE privilege on Core submissions.
        tx.query_one(
            "SELECT pg_advisory_xact_lock(hashtextextended('codenexus_ann:' || $1, 0))",
            &[&submission_id],
        )?;
        let owner_row = tx.query_opt(
            "SELECT s.learner_id
             FROM public.codenexus_v2_assignments a
             JOIN public.codenexus_v2_teaching_proj_submissions s
               ON s.class_id = a.class_id
              AND s.assignment_id = a.assignment_id
              AND s.id = $3
             WHERE a.class_id = $1 AND a.assignment_id = $2 AND $4 = ANY(a.teachers)",
            &[&class_id, &assignment_id, &submission_id, &teacher.id()],
        )?;
        let Some(owner_row) = owner_row else {
            return Err(TeachingWorkflowError::NotFound.into());
        };
        let learner_id: String = owner_row.get(0);
        if tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_code_annotations WHERE submission_id = $1 OFFSET 199 LIMIT 1",
                &[&submission_id],
            )?
            .is_some()
        {
            return Err(TeachingWorkflowError::InvalidInput("annotation_limit_exceeded").into());
        }
        let trimmed = body.trim();
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_code_annotations
                 (class_id, assignment_id, submission_id, line_number, author_id, body)
             VALUES ($1, $2, $3, $4, $5, $6)
             RETURNING id, class_id, assignment_id, submission_id, line_number, author_id, body, created_at, updated_at",
            &[
                &class_id,
                &assignment_id,
                &submission_id,
                &line_number,
                &teacher.id(),
                &trimmed,
            ],
        )?;
        let notif_title = format!("教师在第 {line_number} 行添加了代码批注");
        enqueue_teaching_notification_tx(
            &mut tx,
            &learner_id,
            "code_annotation",
            &notif_title,
            trimmed,
            "#view=classroom",
        )?;
        tx.commit()?;
        Ok(decode_annotation(&row))
    }

    pub fn delete_code_annotation(
        &mut self,
        teacher: &Principal,
        class_id: &str,
        assignment_id: &str,
        annotation_id: i64,
    ) -> Result<bool> {
        if teacher.role() != Role::Teacher {
            return Err(TeachingWorkflowError::Forbidden.into());
        }
        if !valid_id(class_id, 4096) || !valid_id(assignment_id, 4096) || annotation_id <= 0 {
            return Ok(false);
        }
        let deleted = self.client.execute(
            "DELETE FROM public.codenexus_v2_code_annotations ann
             USING public.codenexus_v2_assignments a
             WHERE ann.id = $1
               AND ann.class_id = $2 AND ann.assignment_id = $3
               AND a.class_id = ann.class_id AND a.assignment_id = ann.assignment_id
               AND $4 = ANY(a.teachers)",
            &[&annotation_id, &class_id, &assignment_id, &teacher.id()],
        )?;
        Ok(deleted > 0)
    }

    pub fn request_assignment_revision(
        &mut self,
        teacher: &Principal,
        class_id: &str,
        assignment_id: &str,
        learner_id: &str,
        teacher_note: &str,
    ) -> Result<AssignmentRevisionRecord> {
        if teacher.role() != Role::Teacher {
            return Err(TeachingWorkflowError::Forbidden.into());
        }
        if !valid_id(class_id, 4096)
            || !valid_id(assignment_id, 4096)
            || !valid_id(learner_id, 256)
            || !valid_text(teacher_note, MAX_NOTE_CHARS, true)
        {
            return Err(TeachingWorkflowError::InvalidInput("invalid_revision").into());
        }
        let mut tx = self.client.transaction()?;
        let ok = tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_assignments
                 WHERE class_id = $1 AND assignment_id = $2
                   AND $3 = ANY(teachers) AND $4 = ANY(students)",
                &[&class_id, &assignment_id, &teacher.id(), &learner_id],
            )?
            .is_some();
        if !ok {
            return Err(TeachingWorkflowError::NotFound.into());
        }
        let note = teacher_note.trim();
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_assignment_revisions
                 (class_id, assignment_id, learner_id, status, teacher_note, requested_by, opened_at_ts)
             VALUES ($1, $2, $3, 'required', $4, $5, clock_timestamp())
             ON CONFLICT (class_id, assignment_id, learner_id) DO UPDATE SET
                 status = 'required',
                 teacher_note = EXCLUDED.teacher_note,
                 revision_submission_id = NULL,
                 requested_by = EXCLUDED.requested_by,
                 requested_at = floor(extract(epoch FROM statement_timestamp()))::bigint,
                 submitted_at = NULL,
                 reviewed_by = NULL,
                 reviewed_at = NULL,
                 opened_at_ts = clock_timestamp()
             RETURNING class_id, assignment_id, learner_id, status, teacher_note,
                       revision_submission_id, requested_by, requested_at, submitted_at,
                       reviewed_by, reviewed_at",
            &[&class_id, &assignment_id, &learner_id, &note, &teacher.id()],
        )?;
        enqueue_teaching_notification_tx(
            &mut tx,
            learner_id,
            "revision_request",
            "收到作业订正要求",
            note,
            "#view=classroom",
        )?;
        tx.commit()?;
        Ok(decode_revision(&row))
    }

    pub fn review_assignment_revision(
        &mut self,
        teacher: &Principal,
        class_id: &str,
        assignment_id: &str,
        learner_id: &str,
        approved: bool,
        teacher_note: &str,
    ) -> Result<AssignmentRevisionRecord> {
        if teacher.role() != Role::Teacher {
            return Err(TeachingWorkflowError::Forbidden.into());
        }
        if !valid_id(class_id, 4096)
            || !valid_id(assignment_id, 4096)
            || !valid_id(learner_id, 256)
            || !valid_text(teacher_note, MAX_NOTE_CHARS, true)
        {
            return Err(TeachingWorkflowError::InvalidInput("invalid_revision").into());
        }
        let next_status = if approved { "approved" } else { "rejected" };
        let note = teacher_note.trim();
        let mut tx = self.client.transaction()?;
        // Reconcile any revision submission recorded by Core into `codenexus_v2_submissions`
        // since this revision window opened (single-writer: Teaching is the sole writer to
        // `codenexus_v2_assignment_revisions`).
        tx.execute(
            "UPDATE public.codenexus_v2_assignment_revisions r
             SET status = 'submitted',
                 revision_submission_id = sub.id,
                 submitted_at = sub.received_at,
                 reviewed_at = NULL,
                 reviewed_by = NULL
             FROM (
                 SELECT r2.learner_id, latest.id, latest.received_at
                 FROM public.codenexus_v2_assignment_revisions r2
                 CROSS JOIN LATERAL (
                     SELECT s.id, s.received_at
                     FROM public.codenexus_v2_teaching_proj_submissions s
                     WHERE s.class_id = r2.class_id
                       AND s.assignment_id = r2.assignment_id
                       AND s.learner_id = r2.learner_id
                       AND s.created_at_ts > r2.opened_at_ts
                       AND s.id IS DISTINCT FROM r2.revision_submission_id
                     ORDER BY s.created_at_ts DESC, s.id DESC
                     LIMIT 1
                 ) latest
                 WHERE r2.class_id = $1 AND r2.assignment_id = $2 AND r2.learner_id = $3
                   AND r2.status IN ('required', 'rejected')
             ) sub
             WHERE r.class_id = $1 AND r.assignment_id = $2 AND r.learner_id = sub.learner_id
               AND r.status IN ('required', 'rejected')",
            &[&class_id, &assignment_id, &learner_id],
        )?;
        let row = tx.query_opt(
            "UPDATE public.codenexus_v2_assignment_revisions r
             SET status = $5,
                 teacher_note = CASE WHEN $6 = '' THEN r.teacher_note ELSE $6 END,
                 reviewed_by = $4,
                 reviewed_at = floor(extract(epoch FROM statement_timestamp()))::bigint,
                 opened_at_ts = CASE WHEN $5 = 'rejected' THEN clock_timestamp() ELSE r.opened_at_ts END
             FROM public.codenexus_v2_assignments a
             WHERE r.class_id = $1 AND r.assignment_id = $2 AND r.learner_id = $3 AND r.status = 'submitted'
               AND a.class_id = r.class_id AND a.assignment_id = r.assignment_id
               AND $4 = ANY(a.teachers)
             RETURNING r.class_id, r.assignment_id, r.learner_id, r.status, r.teacher_note,
                       r.revision_submission_id, r.requested_by, r.requested_at, r.submitted_at,
                       r.reviewed_by, r.reviewed_at",
            &[
                &class_id,
                &assignment_id,
                &learner_id,
                &teacher.id(),
                &next_status,
                &note,
            ],
        )?;
        let Some(row) = row else {
            return Err(TeachingWorkflowError::NotFound.into());
        };
        let rev_title = if approved {
            "作业订正已通过复核"
        } else {
            "作业订正被退回，请重新订正"
        };
        enqueue_teaching_notification_tx(
            &mut tx,
            learner_id,
            "revision_review",
            rev_title,
            note,
            "#view=classroom",
        )?;
        tx.commit()?;
        Ok(decode_revision(&row))
    }

    pub fn set_assignment_extension(
        &mut self,
        teacher: &Principal,
        class_id: &str,
        assignment_id: &str,
        learner_id: &str,
        extended_deadline: i64,
        reason: &str,
    ) -> Result<AssignmentExtensionRecord> {
        if teacher.role() != Role::Teacher {
            return Err(TeachingWorkflowError::Forbidden.into());
        }
        if !valid_id(class_id, 4096)
            || !valid_id(assignment_id, 4096)
            || !valid_id(learner_id, 256)
            || !valid_text(reason, MAX_NOTE_CHARS, true)
        {
            return Err(TeachingWorkflowError::InvalidInput("invalid_extension").into());
        }
        let mut tx = self.client.transaction()?;
        let base_row = tx.query_opt(
            "SELECT deadline FROM public.codenexus_v2_assignments
             WHERE class_id = $1 AND assignment_id = $2
               AND $3 = ANY(teachers) AND $4 = ANY(students)",
            &[&class_id, &assignment_id, &teacher.id(), &learner_id],
        )?;
        let Some(base_row) = base_row else {
            return Err(TeachingWorkflowError::NotFound.into());
        };
        let base_deadline: i64 = base_row.get(0);
        if extended_deadline <= base_deadline {
            return Err(
                TeachingWorkflowError::InvalidInput("extension_must_exceed_deadline").into(),
            );
        }
        let reason_trimmed = reason.trim();
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_assignment_extensions
                 (class_id, assignment_id, learner_id, extended_deadline, reason, granted_by)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (class_id, assignment_id, learner_id) DO UPDATE SET
                 extended_deadline = EXCLUDED.extended_deadline,
                 reason = EXCLUDED.reason,
                 granted_by = EXCLUDED.granted_by,
                 granted_at = floor(extract(epoch FROM statement_timestamp()))::bigint
             RETURNING class_id, assignment_id, learner_id, extended_deadline, reason, granted_by, granted_at",
            &[
                &class_id,
                &assignment_id,
                &learner_id,
                &extended_deadline,
                &reason_trimmed,
                &teacher.id(),
            ],
        )?;
        enqueue_teaching_notification_tx(
            &mut tx,
            learner_id,
            "extension_granted",
            "教师已为你设置作业个别延期",
            reason_trimmed,
            "#view=classroom",
        )?;
        tx.commit()?;
        Ok(decode_extension(&row))
    }

    pub fn batch_assignment_workflow(
        &mut self,
        teacher: &Principal,
        class_id: &str,
        assignment_id: &str,
        action: BatchWorkflowAction,
        learner_ids: &[String],
    ) -> Result<BatchWorkflowReport> {
        if teacher.role() != Role::Teacher {
            return Err(TeachingWorkflowError::Forbidden.into());
        }
        if !valid_id(class_id, 4096)
            || !valid_id(assignment_id, 4096)
            || learner_ids.is_empty()
            || learner_ids.len() > 200
        {
            return Err(TeachingWorkflowError::InvalidInput("invalid_batch_workflow").into());
        }
        let mut tx = self.client.transaction()?;
        let row = tx.query_opt(
            "SELECT deadline, students FROM public.codenexus_v2_assignments
             WHERE class_id = $1 AND assignment_id = $2 AND $3 = ANY(teachers)",
            &[&class_id, &assignment_id, &teacher.id()],
        )?;
        let Some(row) = row else {
            return Err(TeachingWorkflowError::NotFound.into());
        };
        let base_deadline: i64 = row.get(0);
        let enrolled: Vec<String> = row.get(1);
        let enrolled_set: std::collections::HashSet<&str> =
            enrolled.iter().map(String::as_str).collect();

        match &action {
            BatchWorkflowAction::RequestRevision { teacher_note } => {
                if !valid_text(teacher_note, MAX_NOTE_CHARS, true) {
                    return Err(TeachingWorkflowError::InvalidInput("invalid_revision").into());
                }
            }
            BatchWorkflowAction::SetExtension {
                extended_deadline,
                reason,
            } => {
                if *extended_deadline <= base_deadline {
                    return Err(TeachingWorkflowError::InvalidInput(
                        "extension_must_exceed_deadline",
                    )
                    .into());
                }
                if !valid_text(reason, MAX_NOTE_CHARS, true) {
                    return Err(TeachingWorkflowError::InvalidInput("invalid_extension").into());
                }
            }
        }

        let mut updated = Vec::new();
        let mut skipped = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for raw_id in learner_ids {
            let lid = raw_id.trim();
            if lid.is_empty() || !seen.insert(lid.to_owned()) {
                continue;
            }
            if !enrolled_set.contains(lid) {
                skipped.push(lid.to_owned());
                continue;
            }
            match &action {
                BatchWorkflowAction::RequestRevision { teacher_note } => {
                    let note = teacher_note.trim();
                    tx.execute(
                        "INSERT INTO public.codenexus_v2_assignment_revisions
                             (class_id, assignment_id, learner_id, status, teacher_note, requested_by, opened_at_ts)
                         VALUES ($1, $2, $3, 'required', $4, $5, clock_timestamp())
                         ON CONFLICT (class_id, assignment_id, learner_id) DO UPDATE SET
                             status = 'required',
                             teacher_note = EXCLUDED.teacher_note,
                             revision_submission_id = NULL,
                             requested_by = EXCLUDED.requested_by,
                             requested_at = floor(extract(epoch FROM statement_timestamp()))::bigint,
                             submitted_at = NULL,
                             reviewed_by = NULL,
                             reviewed_at = NULL,
                             opened_at_ts = clock_timestamp()",
                        &[&class_id, &assignment_id, &lid, &note, &teacher.id()],
                    )?;
                    enqueue_teaching_notification_tx(
                        &mut tx,
                        lid,
                        "revision_request",
                        "收到作业订正要求",
                        note,
                        "#view=classroom",
                    )?;
                }
                BatchWorkflowAction::SetExtension {
                    extended_deadline,
                    reason,
                } => {
                    let r_trim = reason.trim();
                    tx.execute(
                        "INSERT INTO public.codenexus_v2_assignment_extensions
                             (class_id, assignment_id, learner_id, extended_deadline, reason, granted_by)
                         VALUES ($1, $2, $3, $4, $5, $6)
                         ON CONFLICT (class_id, assignment_id, learner_id) DO UPDATE SET
                             extended_deadline = EXCLUDED.extended_deadline,
                             reason = EXCLUDED.reason,
                             granted_by = EXCLUDED.granted_by,
                             granted_at = floor(extract(epoch FROM statement_timestamp()))::bigint",
                        &[
                            &class_id,
                            &assignment_id,
                            &lid,
                            extended_deadline,
                            &r_trim,
                            &teacher.id(),
                        ],
                    )?;
                    enqueue_teaching_notification_tx(
                        &mut tx,
                        lid,
                        "extension_granted",
                        "教师已为你设置作业个别延期",
                        r_trim,
                        "#view=classroom",
                    )?;
                }
            }
            updated.push(lid.to_owned());
        }
        tx.commit()?;
        Ok(BatchWorkflowReport {
            updated_count: updated.len(),
            updated_learners: updated,
            skipped_learners: skipped,
        })
    }

    pub fn delete_assignment_extension(
        &mut self,
        teacher: &Principal,
        class_id: &str,
        assignment_id: &str,
        learner_id: &str,
    ) -> Result<bool> {
        if teacher.role() != Role::Teacher {
            return Err(TeachingWorkflowError::Forbidden.into());
        }
        if !valid_id(class_id, 4096) || !valid_id(assignment_id, 4096) || !valid_id(learner_id, 256)
        {
            return Ok(false);
        }
        let deleted = self.client.execute(
            "DELETE FROM public.codenexus_v2_assignment_extensions ext
             USING public.codenexus_v2_assignments a
             WHERE ext.class_id = $1 AND ext.assignment_id = $2 AND ext.learner_id = $3
               AND a.class_id = ext.class_id AND a.assignment_id = ext.assignment_id
               AND $4 = ANY(a.teachers)",
            &[&class_id, &assignment_id, &learner_id, &teacher.id()],
        )?;
        Ok(deleted > 0)
    }

    pub fn list_grade_appeals(
        &mut self,
        actor: &Principal,
        class_id: &str,
        assignment_id: &str,
    ) -> Result<Option<Vec<GradeAppealRecord>>> {
        if !valid_id(class_id, 4096) || !valid_id(assignment_id, 4096) {
            return Ok(None);
        }
        let is_teacher = actor.role() == Role::Teacher;
        let ok = self
            .client
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_assignments
                 WHERE class_id = $1 AND assignment_id = $2
                   AND (($4 AND $3 = ANY(teachers)) OR (NOT $4 AND $3 = ANY(students)))",
                &[&class_id, &assignment_id, &actor.id(), &is_teacher],
            )?
            .is_some();
        if !ok {
            return Ok(None);
        }
        let rows = if is_teacher {
            self.client.query(
                "SELECT id, class_id, assignment_id, learner_id, submission_id, reason, status,
                        override_score_bp, teacher_reply, handled_by, created_at, resolved_at
                 FROM public.codenexus_v2_grade_appeals
                 WHERE class_id = $1 AND assignment_id = $2
                 ORDER BY (status = 'open') DESC, created_at DESC, id DESC LIMIT 1000",
                &[&class_id, &assignment_id],
            )?
        } else {
            self.client.query(
                "SELECT id, class_id, assignment_id, learner_id, submission_id, reason, status,
                        override_score_bp, teacher_reply, handled_by, created_at, resolved_at
                 FROM public.codenexus_v2_grade_appeals
                 WHERE class_id = $1 AND assignment_id = $2 AND learner_id = $3
                 ORDER BY created_at DESC, id DESC LIMIT 20",
                &[&class_id, &assignment_id, &actor.id()],
            )?
        };
        Ok(Some(rows.iter().map(decode_appeal).collect()))
    }

    pub fn create_grade_appeal(
        &mut self,
        learner: &Principal,
        class_id: &str,
        assignment_id: &str,
        submission_id: Option<&str>,
        reason: &str,
    ) -> Result<GradeAppealRecord> {
        if learner.role() != Role::Student {
            return Err(TeachingWorkflowError::Forbidden.into());
        }
        if !valid_id(class_id, 4096)
            || !valid_id(assignment_id, 4096)
            || !valid_text(reason, MAX_NOTE_CHARS, false)
            || submission_id.is_some_and(|s| !valid_id(s, 256))
        {
            return Err(TeachingWorkflowError::InvalidInput("invalid_appeal").into());
        }
        let mut tx = self.client.transaction()?;
        let enrolled = tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_assignments
                 WHERE class_id = $1 AND assignment_id = $2 AND $3 = ANY(students)",
                &[&class_id, &assignment_id, &learner.id()],
            )?
            .is_some();
        if !enrolled {
            return Err(TeachingWorkflowError::NotFound.into());
        }
        if let Some(sub_id) = submission_id {
            let owned = tx
                .query_opt(
                    "SELECT 1 FROM public.codenexus_v2_teaching_proj_submissions
                     WHERE id = $1 AND class_id = $2 AND assignment_id = $3 AND learner_id = $4",
                    &[&sub_id, &class_id, &assignment_id, &learner.id()],
                )?
                .is_some();
            if !owned {
                return Err(TeachingWorkflowError::NotFound.into());
            }
        }
        lock_account_writes_tx(&mut tx, learner.id())?;
        if tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_grade_appeals
             WHERE class_id = $1 AND assignment_id = $2 AND learner_id = $3 OFFSET 19 LIMIT 1",
                &[&class_id, &assignment_id, &learner.id()],
            )?
            .is_some()
        {
            return Err(TeachingWorkflowError::InvalidInput("appeal_limit_exceeded").into());
        }
        let reason_trimmed = reason.trim();
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_grade_appeals
                 (class_id, assignment_id, learner_id, submission_id, reason, status)
             VALUES ($1, $2, $3, $4, $5, 'open')
             RETURNING id, class_id, assignment_id, learner_id, submission_id, reason, status,
                       override_score_bp, teacher_reply, handled_by, created_at, resolved_at",
            &[
                &class_id,
                &assignment_id,
                &learner.id(),
                &submission_id,
                &reason_trimmed,
            ],
        )?;
        tx.commit()?;
        Ok(decode_appeal(&row))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn resolve_grade_appeal(
        &mut self,
        teacher: &Principal,
        class_id: &str,
        assignment_id: &str,
        appeal_id: i64,
        approved: bool,
        override_score_bp: Option<u16>,
        teacher_reply: &str,
    ) -> Result<GradeAppealRecord> {
        if teacher.role() != Role::Teacher {
            return Err(TeachingWorkflowError::Forbidden.into());
        }
        if !valid_id(class_id, 4096)
            || !valid_id(assignment_id, 4096)
            || appeal_id <= 0
            || !valid_text(teacher_reply, MAX_NOTE_CHARS, false)
            || override_score_bp.is_some_and(|bp| bp > 10_000)
        {
            return Err(TeachingWorkflowError::InvalidInput("invalid_appeal_resolution").into());
        }
        let status = if approved { "approved" } else { "rejected" };
        let bp_i32: Option<i32> = if approved {
            override_score_bp.map(i32::from)
        } else {
            None
        };
        let reply = teacher_reply.trim();
        let mut tx = self.client.transaction()?;
        let existing = tx.query_opt(
            "SELECT ap.status
             FROM public.codenexus_v2_grade_appeals ap
             JOIN public.codenexus_v2_assignments a
               ON a.class_id = ap.class_id AND a.assignment_id = ap.assignment_id
             WHERE ap.id = $1 AND ap.class_id = $2 AND ap.assignment_id = $3
               AND $4 = ANY(a.teachers)
             FOR UPDATE OF ap",
            &[&appeal_id, &class_id, &assignment_id, &teacher.id()],
        )?;
        let Some(existing_row) = existing else {
            return Err(TeachingWorkflowError::NotFound.into());
        };
        let current_status: String = existing_row.get(0);
        if current_status != "open" {
            return Err(TeachingWorkflowError::InvalidInput("appeal_already_resolved").into());
        }
        let row = tx.query_one(
            "UPDATE public.codenexus_v2_grade_appeals
             SET status = $5,
                 override_score_bp = $6,
                 teacher_reply = $7,
                 handled_by = $4,
                 resolved_at = floor(extract(epoch FROM statement_timestamp()))::bigint
             WHERE id = $1 AND class_id = $2 AND assignment_id = $3 AND status = 'open'
             RETURNING id, class_id, assignment_id, learner_id, submission_id,
                       reason, status, override_score_bp, teacher_reply,
                       handled_by, created_at, resolved_at",
            &[
                &appeal_id,
                &class_id,
                &assignment_id,
                &teacher.id(),
                &status,
                &bp_i32,
                &reply,
            ],
        )?;
        let appeal = decode_appeal(&row);
        let ap_title = if approved {
            "成绩申诉已通过"
        } else {
            "成绩申诉已复核驳回"
        };
        enqueue_teaching_notification_tx(
            &mut tx,
            &appeal.learner_id,
            "appeal_resolved",
            ap_title,
            reply,
            "#view=classroom",
        )?;
        tx.commit()?;
        Ok(appeal)
    }

    pub fn list_class_tiers(
        &mut self,
        actor: &Principal,
        class_id: &str,
    ) -> Result<Option<Vec<LearnerTierEntry>>> {
        let Some(class) = self.resolve_class_for_actor(actor, class_id)? else {
            return Ok(None);
        };
        if actor.role() == Role::Student {
            let row = self.client.query_opt(
                "SELECT tier, updated_by, updated_at
                 FROM public.codenexus_v2_class_tiers
                 WHERE class_id = $1 AND learner_id = $2",
                &[&class_id, &actor.id()],
            )?;
            let entry = match row {
                Some(r) => LearnerTierEntry {
                    learner_id: actor.id().to_owned(),
                    tier: r.get(0),
                    updated_by: Some(r.get(1)),
                    updated_at: Some(r.get(2)),
                },
                None => LearnerTierEntry {
                    learner_id: actor.id().to_owned(),
                    tier: "standard".to_owned(),
                    updated_by: None,
                    updated_at: None,
                },
            };
            return Ok(Some(vec![entry]));
        }
        let mut tx = self.client.transaction()?;
        let roster = Self::roster_class(&mut tx, actor, &class)?;
        let rows = tx.query(
            "SELECT learner_id, tier, updated_by, updated_at
             FROM public.codenexus_v2_class_tiers
             WHERE class_id = $1",
            &[&class_id],
        )?;
        tx.commit()?;
        let mut stored: BTreeMap<String, (String, String, i64)> = BTreeMap::new();
        for r in rows {
            stored.insert(r.get(0), (r.get(1), r.get(2), r.get(3)));
        }
        let mut students = roster.students;
        students.sort_unstable();
        Ok(Some(
            students
                .into_iter()
                .map(|sid| match stored.remove(&sid) {
                    Some((tier, by, at)) => LearnerTierEntry {
                        learner_id: sid,
                        tier,
                        updated_by: Some(by),
                        updated_at: Some(at),
                    },
                    None => LearnerTierEntry {
                        learner_id: sid,
                        tier: "standard".to_owned(),
                        updated_by: None,
                        updated_at: None,
                    },
                })
                .collect(),
        ))
    }

    pub fn set_class_tiers(
        &mut self,
        teacher: &Principal,
        class_id: &str,
        updates: &[(String, String)],
    ) -> Result<Vec<LearnerTierEntry>> {
        if teacher.role() != Role::Teacher {
            return Err(TeachingWorkflowError::Forbidden.into());
        }
        let Some(class) = self.resolve_class_for_actor(teacher, class_id)? else {
            return Err(TeachingWorkflowError::NotFound.into());
        };
        if updates.is_empty() || updates.len() > 500 {
            return Err(TeachingWorkflowError::InvalidInput("invalid_tier_batch").into());
        }
        let mut tx = self.client.transaction()?;
        let roster = Self::roster_class(&mut tx, teacher, &class)?;
        let enrolled: BTreeSet<&str> = roster.students.iter().map(String::as_str).collect();
        for (learner_id, tier) in updates {
            let norm = tier.trim().to_ascii_lowercase();
            if !enrolled.contains(learner_id.as_str()) || !VALID_TIERS.contains(&norm.as_str()) {
                return Err(TeachingWorkflowError::InvalidInput("invalid_tier_entry").into());
            }
            tx.execute(
                "INSERT INTO public.codenexus_v2_class_tiers (class_id, learner_id, tier, updated_by)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (class_id, learner_id) DO UPDATE SET
                     tier = EXCLUDED.tier,
                     updated_by = EXCLUDED.updated_by,
                     updated_at = floor(extract(epoch FROM statement_timestamp()))::bigint",
                &[&class_id, learner_id, &norm, &teacher.id()],
            )?;
        }
        tx.commit()?;
        Ok(self
            .list_class_tiers(teacher, class_id)?
            .unwrap_or_default())
    }

    pub fn assignment_workflow_summary(
        &mut self,
        actor: &Principal,
        class_id: &str,
        assignment_id: &str,
    ) -> Result<Option<AssignmentWorkflowSummary>> {
        if !valid_id(class_id, 4096) || !valid_id(assignment_id, 4096) {
            return Ok(None);
        }
        let is_teacher = actor.role() == Role::Teacher;
        let assign_row = self.client.query_opt(
            "SELECT deadline, target_tiers, students
             FROM public.codenexus_v2_assignments
             WHERE class_id = $1 AND assignment_id = $2
               AND (($4 AND $3 = ANY(teachers)) OR (NOT $4 AND $3 = ANY(students)))",
            &[&class_id, &assignment_id, &actor.id(), &is_teacher],
        )?;
        let Some(assign_row) = assign_row else {
            return Ok(None);
        };
        let base_deadline: i64 = assign_row.get(0);
        let target_tiers: Option<Vec<String>> = assign_row.get(1);
        let students: Vec<String> = assign_row.get(2);

        let extensions = if is_teacher {
            self.client.query(
                "SELECT class_id, assignment_id, learner_id, extended_deadline, reason, granted_by, granted_at
                 FROM public.codenexus_v2_assignment_extensions
                 WHERE class_id = $1 AND assignment_id = $2
                 ORDER BY learner_id COLLATE \"C\"",
                &[&class_id, &assignment_id],
            )?
        } else {
            self.client.query(
                "SELECT class_id, assignment_id, learner_id, extended_deadline, reason, granted_by, granted_at
                 FROM public.codenexus_v2_assignment_extensions
                 WHERE class_id = $1 AND assignment_id = $2 AND learner_id = $3",
                &[&class_id, &assignment_id, &actor.id()],
            )?
        }
        .iter()
        .map(decode_extension)
        .collect();

        // Reconcile any revision submissions accepted by Core since each open revision window.
        if is_teacher {
            self.client.execute(
                "UPDATE public.codenexus_v2_assignment_revisions r
                 SET status = 'submitted',
                     revision_submission_id = sub.id,
                     submitted_at = sub.received_at,
                     reviewed_at = NULL,
                     reviewed_by = NULL
                 FROM (
                     SELECT r2.learner_id, latest.id, latest.received_at
                     FROM public.codenexus_v2_assignment_revisions r2
                     CROSS JOIN LATERAL (
                         SELECT s.id, s.received_at
                         FROM public.codenexus_v2_teaching_proj_submissions s
                         WHERE s.class_id = r2.class_id
                           AND s.assignment_id = r2.assignment_id
                           AND s.learner_id = r2.learner_id
                           AND s.created_at_ts > r2.opened_at_ts
                           AND s.id IS DISTINCT FROM r2.revision_submission_id
                         ORDER BY s.created_at_ts DESC, s.id DESC
                         LIMIT 1
                     ) latest
                     WHERE r2.class_id = $1 AND r2.assignment_id = $2
                       AND r2.status IN ('required', 'rejected')
                 ) sub
                 WHERE r.class_id = $1 AND r.assignment_id = $2 AND r.learner_id = sub.learner_id
                   AND r.status IN ('required', 'rejected')",
                &[&class_id, &assignment_id],
            )?;
        } else {
            self.client.execute(
                "UPDATE public.codenexus_v2_assignment_revisions r
                 SET status = 'submitted',
                     revision_submission_id = sub.id,
                     submitted_at = sub.received_at,
                     reviewed_at = NULL,
                     reviewed_by = NULL
                 FROM (
                     SELECT r2.learner_id, latest.id, latest.received_at
                     FROM public.codenexus_v2_assignment_revisions r2
                     CROSS JOIN LATERAL (
                         SELECT s.id, s.received_at
                         FROM public.codenexus_v2_teaching_proj_submissions s
                         WHERE s.class_id = r2.class_id
                           AND s.assignment_id = r2.assignment_id
                           AND s.learner_id = r2.learner_id
                           AND s.created_at_ts > r2.opened_at_ts
                           AND s.id IS DISTINCT FROM r2.revision_submission_id
                         ORDER BY s.created_at_ts DESC, s.id DESC
                         LIMIT 1
                     ) latest
                     WHERE r2.class_id = $1 AND r2.assignment_id = $2 AND r2.learner_id = $3
                       AND r2.status IN ('required', 'rejected')
                 ) sub
                 WHERE r.class_id = $1 AND r.assignment_id = $2 AND r.learner_id = sub.learner_id
                   AND r.status IN ('required', 'rejected')",
                &[&class_id, &assignment_id, &actor.id()],
            )?;
        }

        let revisions = if is_teacher {
            self.client.query(
                "SELECT class_id, assignment_id, learner_id, status, teacher_note,
                        revision_submission_id, requested_by, requested_at, submitted_at,
                        reviewed_by, reviewed_at
                 FROM public.codenexus_v2_assignment_revisions
                 WHERE class_id = $1 AND assignment_id = $2
                 ORDER BY learner_id COLLATE \"C\"",
                &[&class_id, &assignment_id],
            )?
        } else {
            self.client.query(
                "SELECT class_id, assignment_id, learner_id, status, teacher_note,
                        revision_submission_id, requested_by, requested_at, submitted_at,
                        reviewed_by, reviewed_at
                 FROM public.codenexus_v2_assignment_revisions
                 WHERE class_id = $1 AND assignment_id = $2 AND learner_id = $3",
                &[&class_id, &assignment_id, &actor.id()],
            )?
        }
        .iter()
        .map(decode_revision)
        .collect();

        let appeals = self
            .list_grade_appeals(actor, class_id, assignment_id)?
            .unwrap_or_default();

        let mut tiers = BTreeMap::new();
        let tier_rows = if is_teacher {
            self.client.query(
                "SELECT learner_id, tier FROM public.codenexus_v2_class_tiers WHERE class_id = $1",
                &[&class_id],
            )?
        } else {
            self.client.query(
                "SELECT learner_id, tier FROM public.codenexus_v2_class_tiers
                 WHERE class_id = $1 AND learner_id = $2",
                &[&class_id, &actor.id()],
            )?
        };
        if is_teacher {
            for s in &students {
                tiers.insert(s.clone(), "standard".to_owned());
            }
        } else {
            tiers.insert(actor.id().to_owned(), "standard".to_owned());
        }
        for r in tier_rows {
            let sid: String = r.get(0);
            if tiers.contains_key(&sid) {
                tiers.insert(sid, r.get(1));
            }
        }

        Ok(Some(AssignmentWorkflowSummary {
            class_id: class_id.to_owned(),
            assignment_id: assignment_id.to_owned(),
            base_deadline,
            target_tiers,
            extensions,
            revisions,
            appeals,
            tiers,
        }))
    }
}
