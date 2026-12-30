//! Teaching domain store (rosters, assignments, homework, reporting, workflow).

mod assignments;
mod homework;
mod reporting;
mod rosters;
mod workflow;

use postgres::{Client, GenericClient, Transaction};

use codenexus_core::{
    identity::{Principal, Role},
    runtime::{
        service::SessionStore,
        store::{
            catalog::ProblemBindingUnavailable, connect_postgres, connect_postgres_for_reads,
            session_principal_for_client, session_still_active_for_client,
        },
        Result,
    },
};

pub use workflow::{
    filter_students_by_tiers, normalize_target_tiers, AssignmentExtensionRecord,
    AssignmentRevisionRecord, AssignmentWorkflowSummary, BatchWorkflowAction, BatchWorkflowReport,
    CodeAnnotation, GradeAppealRecord, LearnerTierEntry, TeachingWorkflowError, VALID_TIERS,
};

pub struct TeachingStore {
    pub(crate) client: Client,
}

impl TeachingStore {
    pub fn connect(url: &str) -> Result<Self> {
        Ok(Self {
            client: connect_postgres(url)?,
        })
    }

    pub fn connect_for_reads(url: &str) -> Result<Self> {
        Ok(Self {
            client: connect_postgres_for_reads(url)?,
        })
    }

    pub fn session_principal(&mut self, token: &str) -> Result<Option<Principal>> {
        session_principal_for_client(&mut self.client, token)
    }

    pub fn session_still_active(&mut self, token: &str, owner: &str) -> Result<bool> {
        session_still_active_for_client(&mut self.client, token, owner)
    }
}

impl SessionStore for TeachingStore {
    fn connect_for_reads(url: &str) -> Result<Self> {
        Self::connect_for_reads(url)
    }

    fn session_principal(&mut self, token: &str) -> Result<Option<Principal>> {
        Self::session_principal(self, token)
    }

    fn session_still_active(&mut self, token: &str, owner: &str) -> Result<bool> {
        Self::session_still_active(self, token, owner)
    }
}

/// Authorize `(problem_id, revision)` bindings strictly against Teaching's local
/// read-only projections (zero cross-DB SQL to Core).
pub(crate) fn authorize_teaching_problem_bindings(
    tx: &mut Transaction<'_>,
    principal: &Principal,
    bindings: &[(&str, &str)],
) -> Result<()> {
    if principal.role() != Role::Teacher {
        return Err(ProblemBindingUnavailable.into());
    }
    if bindings.is_empty() {
        return Ok(());
    }
    if bindings
        .iter()
        .any(|(problem, revision)| problem.contains('\0') || revision.contains('\0'))
    {
        return Err(ProblemBindingUnavailable.into());
    }
    let mut unique = std::collections::BTreeSet::new();
    let mut problems = Vec::with_capacity(bindings.len());
    let mut revisions = Vec::with_capacity(bindings.len());
    for &(problem, revision) in bindings {
        if unique.insert((problem, revision)) {
            problems.push(problem);
            revisions.push(revision);
        }
    }
    let expected = i64::try_from(problems.len())?;
    let allowed: i64 = tx
        .query_one(
            "SELECT count(*) FROM unnest($1::text[], $2::text[]) AS req(problem_id, revision)
             JOIN public.codenexus_v2_teaching_proj_problem_versions v
               ON v.problem_id = req.problem_id AND v.revision = req.revision
             LEFT JOIN public.codenexus_v2_teaching_proj_problem_authors a
               ON a.problem_id = v.problem_id
             WHERE (
                 (a.teacher_id = $3 AND EXISTS (
                     SELECT FROM public.codenexus_v2_teaching_proj_problem_statements s
                     WHERE s.problem_id = v.problem_id AND s.revision = v.revision
                 ))
                 OR (a.teacher_id IS NULL AND EXISTS (
                     SELECT FROM public.codenexus_v2_teaching_proj_legacy_problem_grants g
                     WHERE g.problem_id = v.problem_id AND g.revision = v.revision AND g.teacher_id = $3
                 ))
                 OR EXISTS (
                     SELECT FROM public.codenexus_v2_teaching_proj_visible_catalog c
                     WHERE c.problem_id = v.problem_id AND c.revision = v.revision
                 )
             )",
            &[&problems, &revisions, &principal.id()],
        )?
        .get(0);
    if allowed != expected {
        return Err(ProblemBindingUnavailable.into());
    }
    Ok(())
}

/// Append a Teaching-originated notification strictly to Teaching's own outbox table.
/// Relayed via Redis Streams (`codenexus:events:notifications`) into `codenexus_community`
/// (and bridged in single-DB mode by trigger).
pub(crate) fn enqueue_teaching_notification_tx(
    client: &mut impl GenericClient,
    recipient_id: &str,
    kind: &str,
    title: &str,
    body: &str,
    link_hash: &str,
) -> Result<()> {
    if recipient_id.trim().is_empty() || title.trim().is_empty() {
        return Ok(());
    }
    let truncated_title: String = title.trim().chars().take(160).collect();
    let truncated_body: String = body.trim().chars().take(500).collect();
    client.execute(
        "INSERT INTO public.codenexus_v2_teaching_notification_outbox
             (recipient_id, kind, title, body, link_hash)
         VALUES ($1, $2, $3, $4, $5)",
        &[
            &recipient_id,
            &kind,
            &truncated_title,
            &truncated_body,
            &link_hash,
        ],
    )?;
    Ok(())
}
