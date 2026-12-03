use postgres::{GenericClient, IsolationLevel, Statement};

use super::contest::MICROS_PER_SECOND;
use super::{ContestScoreboard, ContestScoreboardRow, Result, RunResult, Store};
use crate::identity::{Principal, Role};

const ACCESS_SQL: &str = "SELECT starts_at, standings_revision,
        CASE WHEN NOT $3 AND NOT unfrozen
              AND EXTRACT(EPOCH FROM statement_timestamp()) >= freeze_at
             THEN freeze_at END
     FROM public.codenexus_v2_contests
     WHERE contest_id = $1 AND (
         ($3 AND organizer_id = $2) OR ($4 AND EXISTS (
              SELECT 1 FROM public.codenexus_v2_contest_registrations
              WHERE contest_id = $1 AND learner_id = $2)))";

#[derive(PartialEq, Eq)]
struct Version {
    starts_at_us: i64,
    revision: i64,
    cutoff_us: Option<i64>,
}

#[derive(Default)]
pub(super) struct StandingsCache {
    access: Option<Statement>,
    full: Option<(Version, ContestScoreboard)>,
    frozen: Option<(Version, ContestScoreboard)>,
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
        }))
}

impl Store {
    pub fn contest_scoreboard(
        &mut self,
        principal: &Principal,
        contest_id: &str,
    ) -> Result<Option<ContestScoreboard>> {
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
        let cached = if version.cutoff_us.is_some() {
            &self.standings.frozen
        } else {
            &self.standings.full
        };
        if let Some((cached_version, board)) = cached {
            if *cached_version == version && board.contest_id == contest_id {
                return Ok(Some(board.clone()));
            }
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
        let cache = if version.cutoff_us.is_some() {
            &mut self.standings.frozen
        } else {
            &mut self.standings.full
        };
        *cache = Some((version, board.clone()));
        Ok(Some(board))
    }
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
                        (received_at_us - $2) / 60000000 + 20 * wrong_attempts AS penalty_minutes
                 FROM ordered
                 WHERE result = $4
                 ORDER BY learner_id, problem_id, received_at_us, id
             ), totals AS (
                 SELECT registration.learner_id, COUNT(solves.problem_id) AS solved,
                        COALESCE(SUM(solves.penalty_minutes), 0)::bigint AS penalty_minutes
                 FROM public.codenexus_v2_contest_registrations AS registration
                 LEFT JOIN solves USING (learner_id)
                 WHERE registration.contest_id = $1
                 GROUP BY registration.learner_id
             )
             SELECT learner_id, RANK() OVER (ORDER BY solved DESC, penalty_minutes),
                    solved, penalty_minutes
             FROM totals ORDER BY solved DESC, penalty_minutes, learner_id COLLATE \"C\"",
        &[
            &contest_id,
            starts_at_us,
            cutoff_us,
            &accepted,
            &system_error,
        ],
    )?;
    Ok(ContestScoreboard {
        contest_id: contest_id.to_owned(),
        frozen: cutoff_us.is_some(),
        rows: rows
            .iter()
            .map(|row| ContestScoreboardRow {
                learner_id: row.get(0),
                rank: row.get(1),
                solved: row.get(2),
                penalty_minutes: row.get(3),
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests;
