use std::time::{Duration, Instant};

use super::*;
use crate::identity::{hash_password, login, AccountRecord};
use crate::runtime::store::{ContestDefinition, ContestProblem};
use crate::runtime::TestCase;

const CONTEST: &str = "benchmark-contest";

fn principal(id: &str, role: &str) -> Principal {
    let password = "test password";
    let hash = hash_password(password).unwrap();
    login(
        &AccountRecord {
            id,
            enabled: true,
            role,
            password_hash: &hash,
        },
        password,
    )
    .unwrap()
}

fn elapsed_samples(mut read: impl FnMut(), samples: usize) -> Vec<Duration> {
    let mut durations: Vec<_> = (0..samples)
        .map(|_| {
            let start = Instant::now();
            read();
            start.elapsed()
        })
        .collect();
    durations.sort_unstable();
    durations
}

fn percentiles(samples: &[Duration]) -> [f64; 4] {
    [0.0, 0.5, 0.95, 1.0]
        .map(|p| samples[(p * (samples.len() - 1) as f64).ceil() as usize].as_secs_f64() * 1e6)
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn scoreboard_postgres() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut reader = Store::connect(&url).unwrap();
    let mut writer = Store::connect(&url).unwrap();
    reader.init().unwrap();
    writer.init().unwrap();
    let owner = principal("organizer", "teacher");
    writer
        .create_account(owner.id(), owner.role(), "fixture organizer password")
        .unwrap();
    let learner = principal("entrant-1", "student");
    let newcomer = principal("newcomer", "student");
    let now: i64 = writer
        .client
        .query_one(
            "SELECT floor(extract(epoch from clock_timestamp()))::bigint",
            &[],
        )
        .unwrap()
        .get(0);
    let problems = ["a", "b", "c", "d", "e", "f"];
    for problem in problems {
        writer
            .publish(
                problem,
                "v1",
                &[TestCase {
                    input: "".into(),
                    expected: "".into(),
                }],
            )
            .unwrap();
        writer
            .set_legacy_problem_grant(problem, "v1", owner.id(), true)
            .unwrap();
    }
    writer
        .publish_contest(
            &owner,
            ContestDefinition {
                contest_id: CONTEST,
                starts_at: now - 3600,
                ends_at: now + 3600,
                freeze_at: Some(now + 1200),
                problems: &problems.map(|problem_id| ContestProblem {
                    problem_id,
                    revision: "v1",
                }),
            },
        )
        .unwrap();
    writer
        .client
        .batch_execute(
            "INSERT INTO public.codenexus_v2_contest_registrations
         SELECT 'benchmark-contest', 'entrant-' || n FROM generate_series(1, 1000) AS gs(n);
         INSERT INTO public.codenexus_v2_submissions
             (id, learner_id, problem_id, revision, received_at, source,
              contest_id, contest_official, contest_received_at_us)
         SELECT 'sub-' || n || '-' || a,
                'entrant-' || n, chr(97 + ((n + a) % 6)), 'v1',
                starts_at + a * 120 + n % 97, '\\x'::bytea, contest_id, true,
                (starts_at + a * 120 + n % 97) * 1000000
         FROM public.codenexus_v2_contests
         CROSS JOIN generate_series(1, 1000) AS entrants(n)
         CROSS JOIN generate_series(1, 24) AS attempts(a)
         WHERE contest_id = 'benchmark-contest';
         INSERT INTO public.codenexus_v2_tasks (submission_id, attempt, result)
         SELECT id, 1, to_jsonb(CASE WHEN split_part(id, '-', 3)::int >=
              13 + split_part(id, '-', 2)::int % 14
              THEN 'accepted'::text ELSE 'wrong_answer'::text END)
         FROM public.codenexus_v2_submissions WHERE contest_id = 'benchmark-contest';",
        )
        .unwrap();
    writer.client.batch_execute("VACUUM (ANALYZE)").unwrap();
    let expected = reader
        .contest_scoreboard(&learner, CONTEST)
        .unwrap()
        .unwrap();
    assert_eq!(expected.rows.len(), 1000);
    assert!(!expected.frozen);
    assert!(reader
        .contest_scoreboard(&newcomer, CONTEST)
        .unwrap()
        .is_none());

    // Compare the live authorized path with the same authorization and ranking
    // SQL on the same connection, issuing the rank query on every baseline read.
    if std::env::var_os("CODENEXUS_BENCH_SCOREBOARD").is_some() {
        benchmark_viewer_batch(&mut reader, &expected);
        let access = reader.client.prepare(ACCESS_SQL).unwrap();
        let uncached = |reader: &mut Store| {
            let mut transaction = reader
                .client
                .build_transaction()
                .isolation_level(IsolationLevel::RepeatableRead)
                .read_only(true)
                .start()
                .unwrap();
            let version = authorize(&mut transaction, &access, &learner, CONTEST)
                .unwrap()
                .unwrap();
            let board = calculate(&mut transaction, CONTEST, &version).unwrap();
            transaction.commit().unwrap();
            board
        };
        for _ in 0..5 {
            assert_eq!(uncached(&mut reader), expected);
            assert_eq!(
                reader
                    .contest_scoreboard(&learner, CONTEST)
                    .unwrap()
                    .unwrap(),
                expected
            );
        }
        let fresh = elapsed_samples(
            || {
                std::hint::black_box(uncached(&mut reader));
            },
            100,
        );
        let warm = elapsed_samples(
            || {
                std::hint::black_box(
                    reader
                        .contest_scoreboard(&learner, CONTEST)
                        .unwrap()
                        .unwrap(),
                );
            },
            1000,
        );
        let fresh = percentiles(&fresh);
        let warm = percentiles(&warm);
        println!("scoreboard 1000 entrants, 24000 finished submissions, 6 problems");
        println!("uncached n=100  min/p50/p95/max us: {fresh:.1?}");
        println!("cached n=1000   min/p50/p95/max us: {warm:.1?}");
        println!(
            "p50 {:.1}x, p95 {:.1}x",
            fresh[1] / warm[1],
            fresh[2] / warm[2]
        );
    }

    assert_eq!(
        reader.contest_scoreboard(&owner, CONTEST).unwrap().unwrap(),
        expected
    );
    writer.register_contest(&newcomer, CONTEST).unwrap();
    assert_eq!(
        reader
            .contest_scoreboard(&newcomer, CONTEST)
            .unwrap()
            .unwrap()
            .rows
            .len(),
        1001
    );
    writer
        .client
        .batch_execute(
            "INSERT INTO public.codenexus_v2_submissions
             (id, learner_id, problem_id, revision, received_at, source,
              contest_id, contest_official, contest_received_at_us)
         SELECT 'newcomer-submit', 'newcomer', 'a', 'v1', ends_at - 1, '\\x'::bytea,
                contest_id, true, (ends_at - 1) * 1000000
         FROM public.codenexus_v2_contests WHERE contest_id = 'benchmark-contest';
         INSERT INTO public.codenexus_v2_tasks (submission_id) VALUES ('newcomer-submit');",
        )
        .unwrap();
    let before = reader
        .contest_scoreboard(&newcomer, CONTEST)
        .unwrap()
        .unwrap();
    let claim = writer.claim(60).unwrap().unwrap();
    assert_eq!(claim.submission_id, "newcomer-submit");
    assert!(writer.finish(&claim, RunResult::Accepted).unwrap());
    let after = reader
        .contest_scoreboard(&newcomer, CONTEST)
        .unwrap()
        .unwrap();
    let solved = |board: &ContestScoreboard| {
        board
            .rows
            .iter()
            .find(|row| row.learner_id == "newcomer")
            .unwrap()
            .solved
    };
    assert_eq!(solved(&before), 0);
    assert_eq!(solved(&after), 1);
    writer
        .client
        .execute(
            "UPDATE public.codenexus_v2_contests
             SET freeze_at = ceil(extract(epoch from clock_timestamp()))::bigint + 2
             WHERE contest_id = $1",
            &[&CONTEST],
        )
        .unwrap();
    assert_eq!(
        reader
            .contest_scoreboard(&newcomer, CONTEST)
            .unwrap()
            .unwrap(),
        after
    );
    // Cross the freeze boundary without any write to the scores or contest.
    writer.client.query_one(
        "SELECT pg_sleep(GREATEST(0, freeze_at - extract(epoch from clock_timestamp()))::double precision)
         FROM public.codenexus_v2_contests WHERE contest_id = $1",
        &[&CONTEST],
    ).unwrap();
    let frozen = reader
        .contest_scoreboard(&newcomer, CONTEST)
        .unwrap()
        .unwrap();
    assert!(frozen.frozen);
    assert_eq!(solved(&frozen), 0);
    assert_eq!(
        reader.contest_scoreboard(&owner, CONTEST).unwrap().unwrap(),
        after
    );
    assert_eq!(
        reader
            .contest_scoreboard(&newcomer, CONTEST)
            .unwrap()
            .unwrap(),
        frozen
    );
    let outsider = principal("outsider", "teacher");
    let mut batch_reader = Store::connect(&url).unwrap();
    for _ in 0..2 {
        let boards = batch_reader
            .contest_scoreboard_batch(CONTEST, &[&newcomer, &outsider, &owner, &newcomer])
            .unwrap();
        assert_eq!(boards[0].as_deref(), Some(&frozen));
        assert!(boards[1].is_none());
        assert_eq!(boards[2].as_deref(), Some(&after));
        assert!(Arc::ptr_eq(
            boards[0].as_ref().unwrap(),
            boards[3].as_ref().unwrap()
        ));
    }
    assert!(batch_reader
        .contest_scoreboard_batch(CONTEST, &[&learner; 301])
        .is_err());
    assert!(batch_reader
        .contest_scoreboard_batch("missing", &[&owner])
        .unwrap()[0]
        .is_none());
    std::thread::sleep(Duration::from_secs(1));
    writer
        .client
        .execute(
            "UPDATE public.codenexus_v2_contests
         SET ends_at = floor(extract(epoch from clock_timestamp()))::bigint
         WHERE contest_id = $1",
            &[&CONTEST],
        )
        .unwrap();
    assert_eq!(
        reader
            .contest_scoreboard(&newcomer, CONTEST)
            .unwrap()
            .unwrap(),
        frozen
    );
    writer.unfreeze_contest(&owner, CONTEST).unwrap();
    assert_eq!(
        reader
            .contest_scoreboard(&newcomer, CONTEST)
            .unwrap()
            .unwrap(),
        after
    );
    assert_eq!(
        batch_reader
            .contest_scoreboard_batch(CONTEST, &[&newcomer])
            .unwrap()[0]
            .as_deref(),
        Some(&after)
    );
}

fn benchmark_viewer_batch(reader: &mut Store, expected: &ContestScoreboard) {
    let viewers: Vec<_> = (1..=300)
        .map(|id| Principal::from_active_session(format!("entrant-{id}"), Role::Student))
        .collect();
    let refs: Vec<_> = viewers.iter().collect();
    let mut individual = Vec::new();
    let mut grouped = Vec::new();
    for round in 0..=5 {
        for batch in [round % 2 == 0, round % 2 != 0] {
            let start = Instant::now();
            // Callers can retain their result after the store serves the next viewer.
            if batch {
                let boards = reader.contest_scoreboard_batch(CONTEST, &refs).unwrap();
                let elapsed = start.elapsed();
                assert_eq!(boards.len(), refs.len());
                for board in boards {
                    assert_eq!(board.as_deref(), Some(expected));
                }
                if round > 0 {
                    grouped.push(elapsed);
                }
            } else {
                let boards: Vec<_> = refs
                    .iter()
                    .map(|viewer| reader.contest_scoreboard(viewer, CONTEST).unwrap())
                    .collect();
                let elapsed = start.elapsed();
                assert_eq!(boards.len(), refs.len());
                for board in boards {
                    assert_eq!(board.as_ref(), Some(expected));
                }
                if round > 0 {
                    individual.push(elapsed);
                }
            }
        }
    }
    individual.sort();
    grouped.sort();
    println!(
        "board cohort=300 sequential_hot_ms={:.4} batch_hot_ms={:.4}",
        individual[2].as_secs_f64() * 1000.0,
        grouped[2].as_secs_f64() * 1000.0
    );
}
