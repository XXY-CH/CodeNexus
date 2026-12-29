use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use codenexus_core::ide::{submit, AuthorizedProblem, FormalSubmission, JobReceipt, Language};
use codenexus_core::identity::{hash_password, Principal};
use codenexus_core::judging::SubmissionContext;
use codenexus_core::runtime::{store::Store, TestCase};
use postgres::{Client, NoTls};
use std::sync::Barrier;
use std::thread;
use std::time::{Duration, Instant};

const COUNT: usize = 300;

fn problem(context: SubmissionContext) -> AuthorizedProblem {
    AuthorizedProblem::new(
        "write-capacity-problem".into(),
        "r1".into(),
        context,
        [Language::Python3, Language::Cpp],
        [],
    )
    .unwrap()
}

fn formal(
    principal: &Principal,
    problem: &AuthorizedProblem,
    id: String,
    time: i64,
    language: Language,
) -> FormalSubmission {
    let source = match language {
        Language::Python3 | Language::PyPy3 => "print(42)\n",
        Language::C11 => "#include <stdio.h>\nint main(void) { puts(\"42\"); }\n",
        Language::Cpp | Language::Cpp20 => "#include <iostream>\nint main() { std::cout << 42; }\n",
        Language::NodeJs => "console.log(42);\n",
        Language::Java => {
            "class Main { public static void main(String[] a) { System.out.println(42); } }\n"
        }
        Language::Rust => "fn main() { println!(\"42\"); }\n",
        Language::Go => "package main\nimport \"fmt\"\nfunc main() { fmt.Println(42) }\n",
    };
    submit(
        principal,
        problem,
        JobReceipt::new(id, time).unwrap(),
        language,
        source.into(),
    )
    .unwrap()
}

fn seed(url: &str) -> (Store, Vec<Principal>) {
    let mut store = Store::connect(url).unwrap();
    store.init().unwrap();
    store.set_cpp_enabled(true).unwrap();
    let mut client = Client::connect(url, NoTls).unwrap();
    let mut tx = client.transaction().unwrap();
    let empty: bool = tx
        .query_one(
            "SELECT NOT EXISTS (SELECT FROM public.codenexus_v2_accounts)
                AND NOT EXISTS (SELECT FROM public.codenexus_v2_submissions)
                AND NOT EXISTS (SELECT FROM public.codenexus_v2_problem_versions)",
            &[],
        )
        .unwrap()
        .get(0);
    assert!(empty, "use a dedicated empty PostgreSQL database");
    let count = COUNT as i32;
    let hash = hash_password("write-capacity-fixture").unwrap();
    tx.execute(
        "INSERT INTO public.codenexus_v2_accounts (id, role, password_hash)
         SELECT 'write-capacity-user-' || i, 'student', $2 FROM generate_series(1, $1) AS i",
        &[&count, &hash],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO public.codenexus_v2_sessions (account_id, token_digest, expires_at)
         SELECT 'write-capacity-user-' || i, sha256(decode(lpad(to_hex(i), 64, '0'), 'hex')),
                statement_timestamp() + INTERVAL '1 hour'
         FROM generate_series(1, $1) AS i",
        &[&count],
    )
    .unwrap();
    tx.commit().unwrap();
    store
        .publish(
            "write-capacity-problem",
            "r1",
            &[TestCase {
                input: String::new(),
                expected: "42".into(),
            }],
        )
        .unwrap();
    let principals = (1..=COUNT)
        .map(|index| {
            let mut secret = [0; 32];
            secret[24..].copy_from_slice(&(index as u64).to_be_bytes());
            let principal = store
                .session_principal(&URL_SAFE_NO_PAD.encode(secret))
                .unwrap()
                .unwrap();
            assert_eq!(principal.id(), format!("write-capacity-user-{index}"));
            principal
        })
        .collect();
    (store, principals)
}

fn measure(url: &str, submissions: &[FormalSubmission], workers: usize, batch: bool) -> Duration {
    let barrier = Barrier::new(workers + 1);
    thread::scope(|scope| {
        let workers: Vec<_> = submissions
            .chunks(submissions.len().div_ceil(workers))
            .map(|chunk| {
                let mut store = Store::connect(url).unwrap();
                let chunk: Vec<_> = chunk.iter().collect();
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    if batch {
                        store.enqueue_public_batch(&chunk).unwrap();
                    } else {
                        for submission in chunk {
                            store.enqueue(submission).unwrap();
                        }
                    }
                    Instant::now()
                })
            })
            .collect();
        let started = Instant::now();
        barrier.wait();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap().duration_since(started))
            .max()
            .unwrap()
    })
}

fn check_rows(url: &str, submissions: &[FormalSubmission]) {
    let mut client = Client::connect(url, NoTls).unwrap();
    let ids: Vec<_> = submissions.iter().map(|f| f.submission().id()).collect();
    let rows = client
        .query(
            "SELECT s.id, s.learner_id, s.problem_id, s.revision, s.received_at, s.source, s.language,
                    p.submission_id IS NOT NULL, c.submission_id IS NOT NULL,
                    coalesce(p.attempt, c.attempt),
                    p.result IS NULL AND c.result IS NULL,
                    s.class_id IS NULL AND s.assignment_id IS NULL AND s.contest_id IS NULL
             FROM public.codenexus_v2_submissions s
             LEFT JOIN public.codenexus_v2_tasks p ON p.submission_id = s.id
             LEFT JOIN public.codenexus_v2_cpp_tasks c ON c.submission_id = s.id
             WHERE s.id = ANY($1) ORDER BY s.id COLLATE \"C\"",
            &[&ids],
        )
        .unwrap();
    let mut expected: Vec<_> = submissions.iter().collect();
    expected.sort_by_key(|formal| formal.submission().id());
    assert_eq!(rows.len(), expected.len());
    for (row, formal) in rows.iter().zip(expected) {
        let input = formal.submission();
        let python = formal.language() == Language::Python3;
        assert_eq!(row.get::<_, &str>(0), input.id());
        assert_eq!(row.get::<_, &str>(1), input.learner_id());
        assert_eq!(row.get::<_, &str>(2), input.problem_id());
        assert_eq!(row.get::<_, &str>(3), formal.problem_revision());
        assert_eq!(row.get::<_, i64>(4), input.received_at());
        assert_eq!(row.get::<_, &[u8]>(5), formal.source().as_bytes());
        assert_eq!(
            row.get::<_, &str>(6),
            if python { "python3" } else { "cpp" }
        );
        assert_eq!(row.get::<_, bool>(7), python);
        assert_eq!(row.get::<_, bool>(8), !python);
        assert_eq!(row.get::<_, i64>(9), 0);
        assert!(row.get::<_, bool>(10) && row.get::<_, bool>(11));
    }
}

fn check_contract(url: &str, store: &mut Store, principal: &Principal) {
    let public = problem(SubmissionContext::PublicPractice);
    let existing = formal(
        principal,
        &public,
        "b-existing".into(),
        1,
        Language::Python3,
    );
    let fresh = formal(principal, &public, "a-fresh".into(), 1, Language::Cpp);
    let conflict = formal(
        principal,
        &public,
        "b-existing".into(),
        2,
        Language::Python3,
    );
    let scoped = problem(SubmissionContext::Contest {
        contest_id: "contest".into(),
    });
    let scoped = formal(principal, &scoped, "scoped".into(), 1, Language::Python3);
    store.enqueue_public_batch(&[]).unwrap();
    assert!(store
        .enqueue_public_batch(&vec![&fresh; COUNT + 1])
        .is_err());
    store.enqueue(&existing).unwrap();
    for invalid in [
        &[&fresh, &conflict][..],
        &[&fresh, &scoped],
        &[&fresh, &existing, &conflict],
    ] {
        assert!(store.enqueue_public_batch(invalid).is_err());
        assert!(store
            .status(principal, fresh.submission().id())
            .unwrap()
            .is_none());
    }
    let barrier = Barrier::new(3);
    let batches: [&[&FormalSubmission]; 3] =
        [&[&fresh, &existing], &[&existing, &fresh], &[&fresh]];
    thread::scope(|scope| {
        for batch in batches {
            let mut worker = Store::connect(url).unwrap();
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                if batch.len() == 1 {
                    worker.enqueue(batch[0]).unwrap();
                } else {
                    worker.enqueue_public_batch(batch).unwrap();
                }
            });
        }
    });
    store
        .enqueue_public_batch(&[&fresh, &fresh, &existing])
        .unwrap();
    check_rows(url, &[fresh, existing]);
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database via CODENEXUS_WRITE_CAPACITY_DB"]
fn public_write_capacity() {
    let url = std::env::var("CODENEXUS_WRITE_CAPACITY_DB").unwrap();
    let (mut store, principals) = seed(&url);
    let public = problem(SubmissionContext::PublicPractice);
    check_contract(&url, &mut store, &principals[0]);
    for round in 1..=3 {
        for (batch, workers) in [(false, 4), (true, 1), (true, 2), (true, 3), (true, 4)] {
            let submissions: Vec<_> = principals
                .iter()
                .enumerate()
                .map(|(index, principal)| {
                    formal(
                        principal,
                        &public,
                        format!("round-{round}-{batch}-{workers}-{index:03}"),
                        index as i64,
                        if index % 2 == 0 {
                            Language::Python3
                        } else {
                            Language::Cpp
                        },
                    )
                })
                .collect();
            let elapsed = measure(&url, &submissions, workers, batch);
            check_rows(&url, &submissions);
            eprintln!(
                "write-only round={round} batch={batch} workers={workers} committed={COUNT} elapsed_ms={:.2} submissions_per_second={:.0}",
                elapsed.as_secs_f64() * 1_000.0,
                COUNT as f64 / elapsed.as_secs_f64(),
            );
        }
    }
}
