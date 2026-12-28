use postgres::Row;
use serde::Serialize;

use super::{Principal, Result, Role, StmtKey, Store};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ContestFormat {
    #[default]
    Acm,
    Ioi,
    Oi,
}

impl ContestFormat {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Acm => "ACM",
            Self::Ioi => "IOI",
            Self::Oi => "OI",
        }
    }

    pub(in crate::runtime::store) fn from_db(value: &str) -> Self {
        match value {
            "IOI" => Self::Ioi,
            "OI" => Self::Oi,
            _ => Self::Acm,
        }
    }
}

#[derive(Clone, Copy)]
pub struct ContestOptions<'a> {
    pub title: Option<&'a str>,
    pub format: ContestFormat,
    /// Inclusive. Defaults to the Unix epoch, matching legacy registration.
    pub registration_opens_at: i64,
    /// Exclusive. None uses the contest end.
    pub registration_closes_at: Option<i64>,
    /// Any authenticated user may read the contestant view of the scoreboard.
    pub spectator_scoreboard: bool,
    /// Maximum members per team (1 = individual contest, 2..=5 = team contest).
    pub team_size_max: u8,
    /// Whether participants may submit hack counterexamples against accepted submissions.
    pub allow_hacks: bool,
    /// Automatically unfreeze / reveal OI scoreboard when the contest ends.
    pub auto_unfreeze: bool,
}

impl Default for ContestOptions<'_> {
    fn default() -> Self {
        Self {
            title: None,
            format: ContestFormat::Acm,
            registration_opens_at: 0,
            registration_closes_at: None,
            spectator_scoreboard: false,
            team_size_max: 1,
            allow_hacks: false,
            auto_unfreeze: true,
        }
    }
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
    pub team_size_max: i32,
    pub allow_hacks: bool,
    pub auto_unfreeze: bool,
    pub oi_hidden: bool,
    pub can_replay: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub my_team_id: Option<String>,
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
    let format = ContestFormat::from_db(row.get::<_, &str>("format"));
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
        team_size_max: row.get("team_size_max"),
        allow_hacks: row.get("allow_hacks"),
        auto_unfreeze: row.get("auto_unfreeze"),
        oi_hidden: row.get("oi_hidden"),
        can_replay: row.get("can_replay"),
        my_team_id: row.get("my_team_id"),
        rules: match format {
            ContestFormat::Ioi => IOI_RULES,
            ContestFormat::Oi => OI_RULES,
            ContestFormat::Acm => ACM_RULES,
        },
    }
}

const FREEZE_RULE: &str = "From freeze time, participant and spectator standings use only attempts received before freeze. Organizers see live results and may unfreeze after the end.";
const OI_FREEZE_RULE: &str = "During the contest, verdicts and standings are hidden from participants. After the contest ends, the organizer reveals final scores based on each entrant's last submission per problem.";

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

const OI_RULES: ContestRules = ContestRules {
    format: "OI",
    penalty_minutes_per_wrong_before_first_ac: 0,
    ranking: "Sum each problem's final valid submission score. Equal totals share rank.",
    timing: "Each problem is worth 10000 basis points. Only compile status is visible during the contest; full scores and standings are revealed after the contest ends.",
    freeze: OI_FREEZE_RULE,
};

macro_rules! contest_info_sql {
    ($tail:literal) => {
        concat!(
            "SELECT c.contest_id, coalesce(c.title, c.contest_id) AS title,
                c.starts_at, c.ends_at, c.freeze_at, c.unfrozen,
                ((c.freeze_at IS NOT NULL AND NOT c.unfrozen AND extract(epoch FROM statement_timestamp()) >= c.freeze_at)
                 OR (c.format = 'OI' AND NOT c.unfrozen)) AS frozen,
                ($2 AND c.organizer_id=$1 AND NOT c.unfrozen AND extract(epoch FROM statement_timestamp()) >= c.ends_at
                 AND (c.freeze_at IS NOT NULL OR c.format = 'OI')) AS can_unfreeze,
                c.registration_opens_at, c.format,
                coalesce(c.registration_closes_at, c.ends_at) AS registration_closes_at,
                extract(epoch FROM statement_timestamp()) >= c.registration_opens_at AND
                    extract(epoch FROM statement_timestamp()) < coalesce(c.registration_closes_at, c.ends_at) AS registration_open,
                NOT $2 AND public.codenexus_v2_contest_eligible(
                    c.contest_id, c.eligibility_policy IS NULL, $1) AS registration_eligible,
                NOT $2 AND EXISTS (SELECT FROM public.codenexus_v2_active_contest_registrations r
                    WHERE r.contest_id=c.contest_id AND r.learner_id=$1) AS registered,
                $2 AND c.organizer_id=$1 AS organizer, c.spectator_scoreboard,
                c.team_size_max, c.allow_hacks, c.auto_unfreeze,
                (c.format = 'OI' AND NOT c.unfrozen AND NOT ($2 AND c.organizer_id=$1)) AS oi_hidden,
                (extract(epoch FROM statement_timestamp()) >= c.ends_at
                 AND ((c.freeze_at IS NULL AND c.format <> 'OI') OR c.unfrozen)) AS can_replay,
                (SELECT tm.team_id FROM public.codenexus_v2_contest_team_members tm
                 WHERE tm.contest_id = c.contest_id AND tm.learner_id = $1 LIMIT 1) AS my_team_id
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
