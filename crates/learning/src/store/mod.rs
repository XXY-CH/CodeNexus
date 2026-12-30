//! Learning domain store (decomposed into wrong book, collections, tracks,
//! recommendations, and growth portfolio).

mod collections;
mod portfolio;
mod recommendations;
mod tracks;
mod wrong_book;

use postgres::{Client, Statement};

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

pub use collections::{PersonalList, PersonalListsPage, ProblemShelf};
pub use portfolio::{
    ClassroomGrowthSummary, GrowthPortfolio, LanguageUsageItem, MasteryPortfolioSummary,
    MonthlyGrowthPoint, PortfolioMetrics, PortfolioProfile,
};
pub use recommendations::{ProblemRecommendation, RecommendationsResponse};
pub use tracks::{
    TrackProblemItem, TrackStageDetail, TrackStageInput, TrainingTrackDetail, TrainingTrackInput,
    TrainingTrackSummary,
};
pub use wrong_book::{
    advance_review_stage, compute_tag_mastery_score, MasteryReport, TagMasteryItem, WrongBookEntry,
    WrongBookSummary,
};

#[derive(Clone, Copy)]
pub(crate) enum LearningStmtKey {
    MyProblemLists = 0,
    SavedProblems = 1,
}

pub struct LearningStore {
    pub(crate) client: Client,
    statements: [Option<Statement>; 2],
}

impl LearningStore {
    pub fn connect(url: &str) -> Result<Self> {
        Ok(Self {
            client: connect_postgres(url)?,
            statements: [None, None],
        })
    }

    pub fn connect_for_reads(url: &str) -> Result<Self> {
        Ok(Self {
            client: connect_postgres_for_reads(url)?,
            statements: [None, None],
        })
    }

    pub(crate) fn prepare_cached(
        &mut self,
        key: LearningStmtKey,
        sql: &'static str,
    ) -> Result<Statement> {
        let index = key as usize;
        if let Some(stmt) = &self.statements[index] {
            return Ok(stmt.clone());
        }
        let stmt = self.client.prepare(sql)?;
        self.statements[index] = Some(stmt.clone());
        Ok(stmt)
    }

    pub fn session_principal(&mut self, token: &str) -> Result<Option<Principal>> {
        session_principal_for_client(&mut self.client, token)
    }

    pub fn session_still_active(&mut self, token: &str, owner: &str) -> Result<bool> {
        session_still_active_for_client(&mut self.client, token, owner)
    }
}

impl SessionStore for LearningStore {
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
