//! Teaching domain store (rosters, assignments, homework, reporting, workflow).

mod assignments;
mod homework;
mod reporting;
mod rosters;
mod workflow;

use postgres::Client;

use codenexus_core::{
    identity::Principal,
    runtime::{
        service::SessionStore,
        store::{
            connect_postgres, connect_postgres_for_reads, session_principal_for_client,
            session_still_active_for_client,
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
