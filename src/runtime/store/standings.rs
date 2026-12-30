use std::sync::Arc;

use postgres::{GenericClient, IsolationLevel, Statement};

use super::contest::{ContestFormat, ACM_PENALTY_MINUTES, MICROS_PER_SECOND};
use super::{ContestScoreboard, ContestScoreboardRow, Result, RunResult, Store};
use crate::identity::{Principal, Role};

const ACCESS_SQL: &str = "SELECT starts_at, standings_revision,
        CASE WHEN NOT ($3 AND organizer_id = $2) AND NOT unfrozen
              AND EXTRACT(EPOCH FROM statement_timestamp()) >= freeze_at
             THEN freeze_at END,
        format,
        (format = 'OI' AND NOT unfrozen AND NOT ($3 AND organizer_id = $2)) AS oi_hidden
     FROM public.codenexus_v2_contests
     WHERE contest_id = $1 AND (
         spectator_scoreboard OR ($3 AND organizer_id = $2) OR ($4 AND EXISTS (
              SELECT 1 FROM public.codenexus_v2_active_contest_registrations
              WHERE contest_id = $1 AND learner_id = $2)))";

#[derive(Clone, Copy, PartialEq, Eq)]
struct Version {
    starts_at_us: i64,
    format: ContestFormat,
    oi_hidden: bool,
    revision: i64,
    cutoff_us: Option<i64>,
}

const MAX_CACHED_SCOREBOARDS: usize = 16;

#[derive(Default)]
pub(super) struct StandingsCache {
    access: Option<Statement>,
    batch_access: Option<Statement>,
    entries: Vec<(Version, Arc<ContestScoreboard>)>,
}

fn authorize(
    client: &mut impl GenericClient,
    statement: &Statement,
    principal: &Principal,
    contest_id: &str,
) -> Result<Option<Version>> {
    Ok(client
        .query_opt(
            statement,
            &[
                &contest_id,
                &principal.id(),
                &(principal.role() == Role::Teacher),
                &(principal.role() == Role::Student),
            ],
        )?
        .map(|row| Version {
            starts_at_us: row.get::<_, i64>(0) * MICROS_PER_SECOND,
            revision: row.get(1),
            cutoff_us: row.get::<_, Option<i64>>(2).map(|t| t * MICROS_PER_SECOND),
            format: ContestFormat::from_db(row.get::<_, &str>(3)),
            oi_hidden: row.get(4),
        }))
}

impl Store {
    /// Authorize scoreboard access and compute an authorization-bound cache key
    /// incorporating `standings_revision`, active freeze cutoff, and OI visibility.
    pub fn contest_scoreboard_cache_key(
        &mut self,
        principal: &Principal,
        contest_id: &str,
    ) -> Result<Option<String>> {
        if contest_id.is_empty() || contest_id.contains('\0') {
            return Ok(None);
        }
        let statement = match &self.standings.access {
            Some(statement) => statement.clone(),
            None => {
                let statement = self.client.prepare(ACCESS_SQL)?;
                self.standings.access = Some(statement.clone());
                statement
            }
        };
        let Some(version) = authorize(&mut self.client, &statement, principal, contest_id)? else {
            return Ok(None);
        };
        let cutoff = version
            .cutoff_us
            .map(|c| c.to_string())
            .unwrap_or_else(|| "live".to_owned());
        Ok(Some(format!(
            "codenexus:cache:scoreboard:{contest_id}:{}:{cutoff}:{}",
            version.revision,
            u8::from(version.oi_hidden),
        )))
    }

    pub fn contest_scoreboard(
        &mut self,
        principal: &Principal,
        contest_id: &str,
    ) -> Result<Option<ContestScoreboard>> {
        if contest_id.is_empty() || contest_id.contains('\0') {
            return Ok(None);
        }
        let statement = match &self.standings.access {
            Some(statement) => statement.clone(),
            None => {
                let statement = self.client.prepare(ACCESS_SQL)?;
                self.standings.access = Some(statement.clone());
                statement
            }
        };
        let Some(version) = authorize(&mut self.client, &statement, principal, contest_id)? else {
            return Ok(None);
        };
        if let Some(board) = self.standings.cached(contest_id, version) {
            return Ok(Some(board.as_ref().clone()));
        }

        // Keep the version and rows in the same PostgreSQL snapshot on cache misses.
        let mut transaction = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::RepeatableRead)
            .read_only(true)
            .start()?;
        let Some(version) = authorize(&mut transaction, &statement, principal, contest_id)? else {
            return Ok(None);
        };
        let board = calculate(&mut transaction, contest_id, &version)?;
        transaction.commit()?;
        self.standings.insert(version, Arc::new(board.clone()));
        Ok(Some(board))
    }
}

/// Resolve up to 300 simultaneous viewers of one contest. The ordered rows from
/// this statement bind membership, freeze time and score revision to one snapshot.
const BATCH_ACCESS_SQL: &str = "SELECT c.starts_at, c.standings_revision,
    CASE WHEN NOT (v.teacher AND c.organizer_id=v.id) AND NOT c.unfrozen AND extract(epoch FROM statement_timestamp()) >= c.freeze_at
         THEN c.freeze_at END,
    c.format,
    (c.format = 'OI' AND NOT c.unfrozen AND NOT (v.teacher AND c.organizer_id=v.id)) AS oi_hidden
    FROM unnest($2::text[], $3::boolean[]) WITH ORDINALITY AS v(id, teacher, ord)
    LEFT JOIN public.codenexus_v2_contests c ON c.contest_id=$1 AND (
        c.spectator_scoreboard OR (v.teacher AND c.organizer_id=v.id) OR (NOT v.teacher AND EXISTS (
            SELECT 1 FROM public.codenexus_v2_active_contest_registrations r
            WHERE r.contest_id=c.contest_id AND r.learner_id=v.id)))
    ORDER BY v.ord";

fn viewer_versions(
    client: &mut impl GenericClient,
    statement: &Statement,
    contest: &str,
    ids: &[&str],
    teachers: &[bool],
) -> Result<Vec<Option<Version>>> {
    Ok(client
        .query(statement, &[&contest, &ids, &teachers])?
        .iter()
        .map(|row| {
            row.get::<_, Option<i64>>(0).map(|start| Version {
                starts_at_us: start * MICROS_PER_SECOND,
                revision: row.get(1),
                cutoff_us: row.get::<_, Option<i64>>(2).map(|v| v * MICROS_PER_SECOND),
                format: ContestFormat::from_db(row.get::<_, &str>(3)),
                oi_hidden: row.get(4),
            })
        })
        .collect())
}

impl StandingsCache {
    fn cached(&self, contest: &str, version: Version) -> Option<Arc<ContestScoreboard>> {
        self.entries
            .iter()
            .find(|(key, board)| *key == version && board.contest_id == contest)
            .map(|(_, board)| Arc::clone(board))
    }

    fn insert(&mut self, version: Version, board: Arc<ContestScoreboard>) {
        let frozen = version.cutoff_us.is_some();
        if let Some(pos) = self.entries.iter().position(|(key, existing)| {
            existing.contest_id == board.contest_id
                && (key.cutoff_us.is_some() == frozen)
                && key.oi_hidden == version.oi_hidden
        }) {
            self.entries.remove(pos);
        } else if self.entries.len() >= MAX_CACHED_SCOREBOARDS {
            self.entries.pop();
        }
        self.entries.insert(0, (version, board));
    }
}

impl Store {
    /// Callers supply authenticated principals. Every read rechecks contest access.
    pub fn contest_scoreboard_batch(
        &mut self,
        contest: &str,
        viewers: &[&Principal],
    ) -> Result<Vec<Option<Arc<ContestScoreboard>>>> {
        if viewers.len() > 300 {
            return Err("scoreboard batch exceeds 300 viewers".into());
        }
        if viewers.is_empty() {
            return Ok(Vec::new());
        }
        if contest.is_empty() || contest.contains('\0') {
            return Ok(vec![None; viewers.len()]);
        }
        let (ids, teachers): (Vec<_>, Vec<_>) = viewers
            .iter()
            .map(|p| (p.id(), p.role() == Role::Teacher))
            .unzip();
        let statement = match &self.standings.batch_access {
            Some(s) => s.clone(),
            None => {
                let s = self.client.prepare(BATCH_ACCESS_SQL)?;
                self.standings.batch_access = Some(s.clone());
                s
            }
        };
        let versions = viewer_versions(&mut self.client, &statement, contest, &ids, &teachers)?;
        if let Some(hits) = versions
            .iter()
            .map(|v| match v {
                None => Some(None),
                Some(version) => self.standings.cached(contest, *version).map(Some),
            })
            .collect::<Option<Vec<_>>>()
        {
            return Ok(hits);
        }

        let mut tx = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::RepeatableRead)
            .read_only(true)
            .start()?;
        let versions = viewer_versions(&mut tx, &statement, contest, &ids, &teachers)?;
        // A single contest has at most two different views in the snapshot.
        for version in versions.iter().flatten() {
            if self.standings.cached(contest, *version).is_none() {
                let board = Arc::new(calculate(&mut tx, contest, version)?);
                self.standings.insert(*version, board);
            }
        }
        tx.commit()?;
        Ok(versions
            .into_iter()
            .map(|v| v.and_then(|version| self.standings.cached(contest, version)))
            .collect())
    }
}

pub(super) fn calculate_final_for_rating(
    transaction: &mut postgres::Transaction<'_>,
    contest_id: &str,
    starts_at: i64,
    format: ContestFormat,
    revision: i64,
) -> Result<ContestScoreboard> {
    let version = Version {
        starts_at_us: starts_at * MICROS_PER_SECOND,
        format,
        oi_hidden: false,
        revision,
        cutoff_us: None,
    };
    calculate(transaction, contest_id, &version)
}

fn calculate(
    transaction: &mut postgres::Transaction<'_>,
    contest_id: &str,
    version: &Version,
) -> Result<ContestScoreboard> {
    if version.oi_hidden {
        return Ok(ContestScoreboard {
            contest_id: contest_id.to_owned(),
            frozen: true,
            hidden: true,
            rows: Vec::new(),
        });
    }
    let Version {
        starts_at_us,
        cutoff_us,
        format,
        ..
    } = version;
    match format {
        ContestFormat::Ioi => {
            return calculate_scored(
                transaction,
                contest_id,
                *cutoff_us,
                include_str!("standings/ioi.sql"),
            )
        }
        ContestFormat::Oi => {
            return calculate_scored(
                transaction,
                contest_id,
                *cutoff_us,
                include_str!("standings/oi.sql"),
            )
        }
        ContestFormat::Acm => {}
    }
    let accepted = serde_json::to_value(RunResult::Accepted)?;
    let system_error = serde_json::to_value(RunResult::SystemError)?;
    let rows = transaction.query(
        "WITH entrants AS (
                 SELECT t.team_id AS entrant_id,
                        t.team_id AS team_id,
                        t.name AS team_name,
                        array_agg(m.learner_id ORDER BY m.joined_at ASC, m.learner_id COLLATE \"C\") AS members
                 FROM public.codenexus_v2_contest_teams AS t
                 JOIN public.codenexus_v2_contest_team_members AS m ON m.team_id = t.team_id
                 JOIN public.codenexus_v2_active_contest_registrations AS r
                   ON r.contest_id = m.contest_id AND r.learner_id = m.learner_id
                 WHERE t.contest_id = $1
                 GROUP BY t.team_id, t.name
                 UNION ALL
                 SELECT r.learner_id AS entrant_id,
                        NULL::text AS team_id,
                        NULL::text AS team_name,
                        NULL::text[] AS members
                 FROM public.codenexus_v2_active_contest_registrations AS r
                 WHERE r.contest_id = $1
                   AND NOT EXISTS (
                       SELECT 1 FROM public.codenexus_v2_contest_team_members AS m
                       WHERE m.contest_id = r.contest_id AND m.learner_id = r.learner_id
                   )
             ), attempts AS (
                 SELECT submission.id COLLATE \"C\" AS id,
                        COALESCE(submission.team_id, tm.team_id, submission.learner_id) AS entrant_id,
                        submission.problem_id, submission.contest_received_at_us AS received_at_us,
                        task.result
                 FROM public.codenexus_v2_submissions AS submission
                 LEFT JOIN public.codenexus_v2_contest_team_members AS tm
                   ON tm.contest_id = submission.contest_id AND tm.learner_id = submission.learner_id
                 JOIN public.codenexus_v2_all_tasks AS task ON task.submission_id = submission.id
                 WHERE submission.contest_id = $1 AND submission.contest_official
                   AND ($3::bigint IS NULL OR submission.contest_received_at_us < $3)
                   AND task.result IS NOT NULL AND task.result <> $5
             ), ordered AS (
                 SELECT entrant_id, problem_id, received_at_us, id, result,
                        COUNT(*) FILTER (WHERE result <> $4) OVER (
                            PARTITION BY entrant_id, problem_id ORDER BY received_at_us, id
                        ) AS wrong_attempts
                 FROM attempts
             ), solves AS (
                 SELECT DISTINCT ON (entrant_id, problem_id) entrant_id, problem_id,
                        received_at_us, id,
                        (received_at_us - $2) / 60000000 AS solve_minutes,
                        wrong_attempts,
                        (received_at_us - $2) / 60000000 + $6::bigint * wrong_attempts AS penalty_minutes
                 FROM ordered
                 WHERE result = $4
                 ORDER BY entrant_id, problem_id, received_at_us, id
             ), first_bloods AS (
                 SELECT DISTINCT ON (problem_id) problem_id, entrant_id
                 FROM solves
                 ORDER BY problem_id, received_at_us, id
             ), per_problem AS (
                 SELECT entrant_id, problem_id,
                        COUNT(*) FILTER (WHERE result <> $4) AS total_wrong
                 FROM attempts
                 GROUP BY entrant_id, problem_id
             ), problem_cells AS (
                 SELECT p.entrant_id,
                        jsonb_object_agg(
                            p.problem_id,
                            CASE WHEN s.problem_id IS NOT NULL THEN
                                jsonb_build_object(
                                    'solved', true,
                                    'wrong_attempts', s.wrong_attempts,
                                    'solve_minutes', s.solve_minutes,
                                    'first_blood', (fb.entrant_id IS NOT NULL)
                                )
                            ELSE
                                jsonb_build_object(
                                    'solved', false,
                                    'wrong_attempts', p.total_wrong
                                )
                            END
                        ) AS cells
                 FROM per_problem p
                 LEFT JOIN solves s USING (entrant_id, problem_id)
                 LEFT JOIN first_bloods fb ON fb.problem_id = s.problem_id AND fb.entrant_id = s.entrant_id
                 GROUP BY p.entrant_id
             ), totals AS (
                 SELECT e.entrant_id, e.team_id, e.team_name, e.members,
                        COUNT(solves.problem_id) AS solved,
                        COALESCE(SUM(solves.penalty_minutes), 0)::bigint AS penalty_minutes
                 FROM entrants AS e
                 LEFT JOIN solves USING (entrant_id)
                 GROUP BY e.entrant_id, e.team_id, e.team_name, e.members
             )
             SELECT totals.entrant_id, RANK() OVER (ORDER BY totals.solved DESC, totals.penalty_minutes),
                    totals.solved, totals.penalty_minutes, COALESCE(pc.cells, '{}'::jsonb),
                    totals.team_id, totals.team_name, totals.members
             FROM totals
             LEFT JOIN problem_cells pc USING (entrant_id)
             ORDER BY totals.solved DESC, totals.penalty_minutes, totals.entrant_id COLLATE \"C\"",
        &[
            &contest_id,
            starts_at_us,
            cutoff_us,
            &accepted,
            &system_error,
            &ACM_PENALTY_MINUTES,
        ],
    )?;
    Ok(ContestScoreboard {
        contest_id: contest_id.to_owned(),
        frozen: cutoff_us.is_some(),
        hidden: false,
        rows: rows
            .into_iter()
            .map(|row| {
                Ok(ContestScoreboardRow {
                    learner_id: row.get(0),
                    team_id: row.get(5),
                    team_name: row.get(6),
                    team_members: row.get(7),
                    rank: row.get(1),
                    solved: row.get(2),
                    penalty_minutes: row.get(3),
                    total_basis_points: None,
                    problem_basis_points: None,
                    problem_results: Some(serde_json::from_value(row.get(4))?),
                })
            })
            .collect::<Result<_>>()?,
    })
}

fn calculate_scored(
    transaction: &mut postgres::Transaction<'_>,
    contest_id: &str,
    cutoff_us: Option<i64>,
    sql: &str,
) -> Result<ContestScoreboard> {
    let rows = transaction.query(sql, &[&contest_id, &cutoff_us])?;
    Ok(ContestScoreboard {
        contest_id: contest_id.to_owned(),
        frozen: cutoff_us.is_some(),
        hidden: false,
        rows: rows
            .into_iter()
            .map(|row| {
                Ok(ContestScoreboardRow {
                    learner_id: row.get(0),
                    team_id: row.get(5),
                    team_name: row.get(6),
                    team_members: row.get(7),
                    rank: row.get(1),
                    solved: row.get(2),
                    penalty_minutes: 0,
                    total_basis_points: Some(row.get(3)),
                    problem_basis_points: Some(serde_json::from_value(row.get(4))?),
                    problem_results: None,
                })
            })
            .collect::<Result<_>>()?,
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod cache_tests {
    use super::*;

    fn board(id: &str, frozen: bool) -> Arc<ContestScoreboard> {
        Arc::new(ContestScoreboard {
            contest_id: id.to_owned(),
            frozen,
            hidden: false,
            rows: Vec::new(),
        })
    }

    #[test]
    fn standings_cache_holds_multiple_contests_and_evicts_bounded() {
        let mut cache = StandingsCache::default();
        let v_full = Version {
            starts_at_us: 1,
            format: ContestFormat::Acm,
            oi_hidden: false,
            revision: 1,
            cutoff_us: None,
        };
        let v_frozen = Version {
            cutoff_us: Some(100),
            ..v_full
        };
        cache.insert(v_full, board("c1", false));
        cache.insert(v_frozen, board("c1", true));
        cache.insert(v_full, board("c2", false));
        assert!(cache.cached("c1", v_full).is_some());
        assert!(cache.cached("c1", v_frozen).is_some());
        assert!(cache.cached("c2", v_full).is_some());

        // Revision bump invalidates old cached entry for the same contest/freeze view.
        let v_next = Version {
            revision: 2,
            ..v_full
        };
        assert!(cache.cached("c1", v_next).is_none());
        cache.insert(v_next, board("c1", false));
        assert!(cache.cached("c1", v_next).is_some());
        assert!(cache.cached("c1", v_full).is_none());

        // Bounded eviction caps memory at MAX_CACHED_SCOREBOARDS.
        for i in 0..(MAX_CACHED_SCOREBOARDS + 5) {
            cache.insert(v_full, board(&format!("contest-{i}"), false));
        }
        assert_eq!(cache.entries.len(), MAX_CACHED_SCOREBOARDS);
    }
}
