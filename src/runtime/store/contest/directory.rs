use postgres::Row;
use serde::Serialize;

use super::{Principal, Result, Role, StmtKey, Store};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ContestFormat {
    #[default]
    Acm,
    Ioi,
}

impl ContestFormat {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Acm => "ACM",
            Self::Ioi => "IOI",
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct ContestOptions<'a> {
    pub title: Option<&'a str>,
    pub format: ContestFormat,
    /// Inclusive. Defaults to the Unix epoch, matching legacy registration.
    pub registration_opens_at: i64,
    /// Exclusive. None uses the contest end.
    pub registration_closes_at: Option<i64>,
    /// Any authenticated user may read the contestant view of the scoreboard.
    pub spectator_scoreboard: bool,
}

#[derive(Debug, Serialize)]
pub struct ContestInfo {
    pub contest_id: String,
    pub title: String,
    pub starts_at: i64,
    pub ends_at: i64,
    pub freeze_at: Option<i64>,
    pub unfrozen: bool,
    pub frozen: bool,
    pub can_unfreeze: bool,
    pub registration_opens_at: i64,
    pub registration_closes_at: i64,
    pub registration_open: bool,
    /// The signed-in student belongs to this contest's enrollment audience.
    pub registration_eligible: bool,
    pub registered: bool,
    pub organizer: bool,
    pub spectator_scoreboard: bool,
    pub rules: ContestRules,
}

/// Published ranking and freeze policy.
#[derive(Debug, Serialize)]
pub struct ContestRules {
    pub format: &'static str,
    pub penalty_minutes_per_wrong_before_first_ac: u16,
    pub ranking: &'static str,
    pub timing: &'static str,
    pub freeze: &'static str,
}

pub(in crate::runtime::store) const ACM_PENALTY_MINUTES: i64 = 20;

#[derive(Debug, Serialize)]
pub struct ContestListing {
    pub contests: Vec<ContestInfo>,
    pub next: Option<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ContestProblemVersion {
    pub problem_id: String,
    pub revision: String,
}

fn contest_info(row: &Row) -> ContestInfo {
    ContestInfo {
        contest_id: row.get("contest_id"),
        title: row.get("title"),
        starts_at: row.get("starts_at"),
        ends_at: row.get("ends_at"),
        freeze_at: row.get("freeze_at"),
        unfrozen: row.get("unfrozen"),
        frozen: row.get("frozen"),
        can_unfreeze: row.get("can_unfreeze"),
        registration_opens_at: row.get("registration_opens_at"),
        registration_closes_at: row.get("registration_closes_at"),
        registration_open: row.get("registration_open"),
        registration_eligible: row.get("registration_eligible"),
        registered: row.get("registered"),
        organizer: row.get("organizer"),
        spectator_scoreboard: row.get("spectator_scoreboard"),
        rules: if row.get::<_, bool>("is_ioi") {
            IOI_RULES
        } else {
            ACM_RULES
        },
    }
}

const FREEZE_RULE: &str = "From freeze time, participant and spectator standings use only attempts received before freeze. Organizers see live results and may unfreeze after the end.";

const ACM_RULES: ContestRules = ContestRules {
    format: "ACM",
    penalty_minutes_per_wrong_before_first_ac: ACM_PENALTY_MINUTES as u16,
    ranking: "Most solved, then lowest penalty. Equal scores and penalties share rank.",
    timing: "Each solved problem counts whole minutes to first AC plus wrong attempts before it. System errors are excluded. Server receipt time determines official attempts in [start, end).",
    freeze: FREEZE_RULE,
};

const IOI_RULES: ContestRules = ContestRules {
    format: "IOI",
    penalty_minutes_per_wrong_before_first_ac: 0,
    ranking: "Sum each problem's highest valid score. Equal totals share rank.",
    timing: "Each problem is worth 10000 basis points. Server receipt time determines official attempts in [start, end). Pending attempts and system errors do not contribute.",
    freeze: FREEZE_RULE,
};

macro_rules! contest_info_sql {
    ($tail:literal) => {
        concat!(
            "SELECT c.contest_id, coalesce(c.title, c.contest_id) AS title,
                c.starts_at, c.ends_at, c.freeze_at, c.unfrozen,
                (c.freeze_at IS NOT NULL AND NOT c.unfrozen AND extract(epoch FROM statement_timestamp()) >= c.freeze_at) AS frozen,
                ($2 AND c.organizer_id=$1 AND c.freeze_at IS NOT NULL AND NOT c.unfrozen AND extract(epoch FROM statement_timestamp()) >= c.ends_at) AS can_unfreeze,
                c.registration_opens_at, c.format = 'IOI' AS is_ioi,
                coalesce(c.registration_closes_at, c.ends_at) AS registration_closes_at,
                extract(epoch FROM statement_timestamp()) >= c.registration_opens_at AND
                    extract(epoch FROM statement_timestamp()) < coalesce(c.registration_closes_at, c.ends_at) AS registration_open,
                NOT $2 AND public.codenexus_v2_contest_eligible(
                    c.contest_id, c.eligibility_policy IS NULL, $1) AS registration_eligible,
                NOT $2 AND EXISTS (SELECT FROM public.codenexus_v2_active_contest_registrations r
                    WHERE r.contest_id=c.contest_id AND r.learner_id=$1) AS registered,
                $2 AND c.organizer_id=$1 AS organizer, c.spectator_scoreboard
                FROM public.codenexus_v2_contests c ",
            $tail
        )
    };
}

const CONTESTS_SQL: &str = contest_info_sql!(
    "WHERE $3::text IS NULL OR c.contest_id COLLATE \"C\" > $3
     ORDER BY c.contest_id COLLATE \"C\" LIMIT $4"
);
const CONTEST_INFO_SQL: &str = contest_info_sql!("WHERE c.contest_id = $3");
const CONTEST_PROBLEMS_SQL: &str = "SELECT problem_id, revision FROM public.codenexus_v2_visible_contest_problems($1,$2,$3) ORDER BY problem_id COLLATE \"C\"";

impl Store {
    /// A signed-in viewer can discover published schedules and rules before registering.
    pub fn contests(
        &mut self,
        viewer: &Principal,
        after: Option<&str>,
        limit: u16,
    ) -> Result<ContestListing> {
        if !(1..=100).contains(&limit) {
            return Err("contest list limit must be 1..100".into());
        }
        if after.is_some_and(|v| v.contains('\0')) {
            return Err("invalid contest cursor".into());
        }
        let stmt = self.prepare_cached(StmtKey::Contests, CONTESTS_SQL)?;
        let rows = self.client.query(
            &stmt,
            &[
                &viewer.id(),
                &(viewer.role() == Role::Teacher),
                &after,
                &(i64::from(limit) + 1),
            ],
        )?;
        let contests: Vec<_> = rows
            .iter()
            .take(usize::from(limit))
            .map(contest_info)
            .collect();
        let next = contests
            .last()
            .filter(|_| rows.len() > usize::from(limit))
            .map(|last| last.contest_id.clone());
        Ok(ContestListing { contests, next })
    }

    pub fn contest_info(
        &mut self,
        viewer: &Principal,
        contest_id: &str,
    ) -> Result<Option<ContestInfo>> {
        if contest_id.is_empty() || contest_id.contains('\0') {
            return Ok(None);
        }
        let stmt = self.prepare_cached(StmtKey::ContestInfo, CONTEST_INFO_SQL)?;
        Ok(self
            .client
            .query_opt(
                &stmt,
                &[&viewer.id(), &(viewer.role() == Role::Teacher), &contest_id],
            )?
            .as_ref()
            .map(contest_info))
    }

    /// Organizers can preview. Registered students gain access at start, including for upsolving.
    /// Use scoped_problem for the statement and public samples of a listed version.
    pub fn contest_problems(
        &mut self,
        viewer: &Principal,
        contest_id: &str,
    ) -> Result<Vec<ContestProblemVersion>> {
        if contest_id.is_empty() || contest_id.contains('\0') {
            return Ok(Vec::new());
        }
        let stmt = self.prepare_cached(StmtKey::ContestProblems, CONTEST_PROBLEMS_SQL)?;
        let rows = self.client.query(
            &stmt,
            &[&contest_id, &viewer.id(), &(viewer.role() == Role::Teacher)],
        )?;
        Ok(rows
            .iter()
            .map(|row| ContestProblemVersion {
                problem_id: row.get(0),
                revision: row.get(1),
            })
            .collect())
    }
}
