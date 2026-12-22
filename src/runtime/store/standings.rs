use std::sync::Arc;

use postgres::{GenericClient, IsolationLevel, Statement};

use super::contest::{ACM_PENALTY_MINUTES, MICROS_PER_SECOND};
use super::{ContestScoreboard, ContestScoreboardRow, Result, RunResult, Store};
use crate::identity::{Principal, Role};

const ACCESS_SQL: &str = "SELECT starts_at, standings_revision,
        CASE WHEN NOT ($3 AND organizer_id = $2) AND NOT unfrozen
              AND EXTRACT(EPOCH FROM statement_timestamp()) >= freeze_at
             THEN freeze_at END, format = 'IOI'
     FROM public.codenexus_v2_contests
     WHERE contest_id = $1 AND (
         spectator_scoreboard OR ($3 AND organizer_id = $2) OR ($4 AND EXISTS (
              SELECT 1 FROM public.codenexus_v2_active_contest_registrations
              WHERE contest_id = $1 AND learner_id = $2)))";

#[derive(Clone, Copy, PartialEq, Eq)]
struct Version {
    starts_at_us: i64,
    ioi: bool,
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
            ioi: row.get(3),
            cutoff_us: row.get::<_, Option<i64>>(2).map(|t| t * MICROS_PER_SECOND),
        }))
}

impl Store {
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
         THEN c.freeze_at END, c.format = 'IOI'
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
                ioi: row.get(3),
                cutoff_us: row.get::<_, Option<i64>>(2).map(|v| v * MICROS_PER_SECOND),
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
        if let Some(pos) = self
            .entries
            .iter()
            .position(|(key, existing)| {
                existing.contest_id == board.contest_id && (key.cutoff_us.is_some() == frozen)
            })
        {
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
    ioi: bool,
    revision: i64,
) -> Result<ContestScoreboard> {
    let version = Version {
        starts_at_us: starts_at * MICROS_PER_SECOND,
        ioi,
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
    let Version {
        starts_at_us,
        cutoff_us,
        ..
    } = version;
    if version.ioi {
        return calculate_ioi(transaction, contest_id, *cutoff_us);
    }
    let accepted = serde_json::to_value(RunResult::Accepted)?;
    let system_error = serde_json::to_value(RunResult::SystemError)?;
    let rows = transaction.query(
        "WITH attempts AS (
                 SELECT submission.id COLLATE \"C\" AS id, submission.learner_id,
                        submission.problem_id, submission.contest_received_at_us AS received_at_us,
                        task.result
                 FROM public.codenexus_v2_submissions AS submission
                 JOIN public.codenexus_v2_all_tasks AS task ON task.submission_id = submission.id
                 WHERE submission.contest_id = $1 AND submission.contest_official
                   AND ($3::bigint IS NULL OR submission.contest_received_at_us < $3)
                   AND task.result IS NOT NULL AND task.result <> $5
             ), ordered AS (
                 SELECT learner_id, problem_id, received_at_us, id, result,
                        COUNT(*) FILTER (WHERE result <> $4) OVER (
                            PARTITION BY learner_id, problem_id ORDER BY received_at_us, id
                        ) AS wrong_attempts
                 FROM attempts
             ), solves AS (
                 SELECT DISTINCT ON (learner_id, problem_id) learner_id, problem_id,
                        received_at_us, id,
                        (received_at_us - $2) / 60000000 AS solve_minutes,
                        wrong_attempts,
                        (received_at_us - $2) / 60000000 + $6::bigint * wrong_attempts AS penalty_minutes
                 FROM ordered
                 WHERE result = $4
                 ORDER BY learner_id, problem_id, received_at_us, id
             ), first_bloods AS (
                 SELECT DISTINCT ON (problem_id) problem_id, learner_id
                 FROM solves
                 ORDER BY problem_id, received_at_us, id
             ), per_problem AS (
                 SELECT learner_id, problem_id,
                        COUNT(*) FILTER (WHERE result <> $4) AS total_wrong
                 FROM attempts
                 GROUP BY learner_id, problem_id
             ), problem_cells AS (
                 SELECT p.learner_id,
                        jsonb_object_agg(
                            p.problem_id,
                            CASE WHEN s.problem_id IS NOT NULL THEN
                                jsonb_build_object(
                                    'solved', true,
                                    'wrong_attempts', s.wrong_attempts,
                                    'solve_minutes', s.solve_minutes,
                                    'first_blood', (fb.learner_id IS NOT NULL)
                                )
                            ELSE
                                jsonb_build_object(
                                    'solved', false,
                                    'wrong_attempts', p.total_wrong
                                )
                            END
                        ) AS cells
                 FROM per_problem p
                 LEFT JOIN solves s USING (learner_id, problem_id)
                 LEFT JOIN first_bloods fb ON fb.problem_id = s.problem_id AND fb.learner_id = s.learner_id
                 GROUP BY p.learner_id
             ), totals AS (
                 SELECT registration.learner_id, COUNT(solves.problem_id) AS solved,
                        COALESCE(SUM(solves.penalty_minutes), 0)::bigint AS penalty_minutes
                 FROM public.codenexus_v2_active_contest_registrations AS registration
                 LEFT JOIN solves USING (learner_id)
                 WHERE registration.contest_id = $1
                 GROUP BY registration.learner_id
             )
             SELECT totals.learner_id, RANK() OVER (ORDER BY totals.solved DESC, totals.penalty_minutes),
                    totals.solved, totals.penalty_minutes, COALESCE(pc.cells, '{}'::jsonb)
             FROM totals
             LEFT JOIN problem_cells pc USING (learner_id)
             ORDER BY totals.solved DESC, totals.penalty_minutes, totals.learner_id COLLATE \"C\"",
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
        rows: rows
            .into_iter()
            .map(|row| {
                Ok(ContestScoreboardRow {
                    learner_id: row.get(0),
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

fn calculate_ioi(
    transaction: &mut postgres::Transaction<'_>,
    contest_id: &str,
    cutoff_us: Option<i64>,
) -> Result<ContestScoreboard> {
    let rows = transaction.query(
        include_str!("standings/ioi.sql"),
        &[&contest_id, &cutoff_us],
    )?;
    Ok(ContestScoreboard {
        contest_id: contest_id.to_owned(),
        frozen: cutoff_us.is_some(),
        rows: rows
            .into_iter()
            .map(|row| {
                Ok(ContestScoreboardRow {
                    learner_id: row.get(0),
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
            rows: Vec::new(),
        })
    }

    #[test]
    fn standings_cache_holds_multiple_contests_and_evicts_bounded() {
        let mut cache = StandingsCache::default();
        let v_full = Version {
            starts_at_us: 1,
            ioi: false,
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
