use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use codenexus_core::identity::hash_password;
use codenexus_core::judging::JudgeResult;
use codenexus_core::runtime::poll::{PollConfig, PollDispatcher, PollOutcome};
use codenexus_core::runtime::store::Store;
use codenexus_core::runtime::RunResult;
use postgres::{Client, NoTls};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use tokio::task::JoinSet;

const WORKERS: usize = 4;
const LARGE: usize = 30_000;
const SMALL: usize = 300;
const QUEUE_CAPACITY: usize = 32_768;

struct Request {
    token: String,
    submission: String,
    owner: bool,
    finished: bool,
}

impl Request {
    fn new(index: usize) -> Self {
        let owner = !index.is_multiple_of(20);
        let submission_index = if owner { index } else { index - 1 };
        let mut secret = [0; 32];
        secret[24..].copy_from_slice(&(index as u64).to_be_bytes());
        Self {
            token: URL_SAFE_NO_PAD.encode(secret),
            submission: format!("capacity-submission-{submission_index}"),
            owner,
            finished: submission_index % 2 == 0,
        }
    }

    fn validate(&self, outcome: PollOutcome) -> Result<(), String> {
        match outcome {
            PollOutcome::NotFound if !self.owner => Ok(()),
            PollOutcome::Found(status) if self.owner => {
                let (state, result, score) = if self.finished {
                    (
                        "finished",
                        Some(RunResult::Accepted),
                        Some(JudgeResult::FULL_SCORE),
                    )
                } else {
                    ("queued", None, None)
                };
                if status.submission_id == self.submission
                    && status.problem_id == "capacity-problem"
                    && status.revision == "r1"
                    && status.state == state
                    && status.result == result
                    && status.score_basis_points == score
                {
                    Ok(())
                } else {
                    Err(format!(
                        "invalid status for {}: {status:?}",
                        self.submission
                    ))
                }
            }
            other => Err(format!(
                "unexpected outcome for {}: {other:?}",
                self.submission
            )),
        }
    }
}

fn seed(url: &str) {
    Store::connect(url).unwrap().init().unwrap();
    let mut client = Client::connect(url, NoTls).unwrap();
    let mut tx = client.transaction().unwrap();
    let empty: bool = tx
        .query_one(
            "SELECT NOT EXISTS (SELECT 1 FROM public.codenexus_v2_accounts)
                AND NOT EXISTS (SELECT 1 FROM public.codenexus_v2_submissions)
                AND NOT EXISTS (SELECT 1 FROM public.codenexus_v2_problem_versions)",
            &[],
        )
        .unwrap()
        .get(0);
    assert!(empty, "use a dedicated empty PostgreSQL database");
    let count = i64::try_from(LARGE).unwrap();
    let password_hash = hash_password("capacity-fixture-example").unwrap();
    tx.execute(
        "INSERT INTO public.codenexus_v2_accounts (id, role, password_hash)
         SELECT 'capacity-user-' || i, 'student', $2 FROM generate_series(1, $1::bigint) AS i",
        &[&count, &password_hash],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO public.codenexus_v2_sessions (account_id, token_digest, expires_at)
         SELECT 'capacity-user-' || i, sha256(decode(lpad(to_hex(i), 64, '0'), 'hex')),
                statement_timestamp() + INTERVAL '12 hours'
         FROM generate_series(1, $1::bigint) AS i",
        &[&count],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO public.codenexus_v2_problem_versions (problem_id, revision, cases)
         VALUES ('capacity-problem', 'r1', '[{\"input\":\"\",\"expected\":\"\"}]')",
        &[],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO public.codenexus_v2_submissions
            (id, learner_id, problem_id, revision, received_at, source, language)
         SELECT 'capacity-submission-' || i, 'capacity-user-' || i, 'capacity-problem',
                'r1', 0, 'example', CASE WHEN i % 4 < 2 THEN 'python3' ELSE 'cpp' END
         FROM generate_series(1, $1::bigint) AS i",
        &[&count],
    )
    .unwrap();
    for table in ["codenexus_v2_tasks", "codenexus_v2_cpp_tasks"] {
        tx.execute(
            &format!(
                "INSERT INTO public.{table} (submission_id, attempt, result)
                 SELECT 'capacity-submission-' || i,
                        CASE WHEN i % 2 = 0 THEN 1 ELSE 0 END,
                        CASE WHEN i % 2 = 0 THEN '\"accepted\"'::jsonb END
                 FROM generate_series(1, $1::bigint) AS i WHERE (i % 4 < 2) = $2::boolean"
            ),
            &[&count, &(table == "codenexus_v2_tasks")],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    client
        .batch_execute(
            "ANALYZE public.codenexus_v2_accounts;
             ANALYZE public.codenexus_v2_sessions;
             ANALYZE public.codenexus_v2_submissions;
             ANALYZE public.codenexus_v2_tasks;
             ANALYZE public.codenexus_v2_cpp_tasks;",
        )
        .unwrap();
}

type Reply = Result<PollOutcome, String>;
type Job = (Arc<Request>, oneshot::Sender<Reply>);

fn baseline(
    url: &str,
    connection_count: usize,
) -> (mpsc::SyncSender<Job>, Vec<thread::JoinHandle<()>>) {
    let (sender, receiver) = mpsc::sync_channel::<Job>(QUEUE_CAPACITY);
    let receiver = Arc::new(Mutex::new(receiver));
    let workers = (0..connection_count)
        .map(|_| {
            let receiver = Arc::clone(&receiver);
            let mut store = Store::connect(url).unwrap();
            thread::spawn(move || loop {
                let job = receiver.lock().unwrap().recv();
                let Ok((request, reply)) = job else { break };
                let outcome = store
                    .session_principal(&request.token)
                    .and_then(|principal| match principal {
                        Some(principal) => store
                            .status(&principal, &request.submission)
                            .map(|status| status.map_or(PollOutcome::NotFound, PollOutcome::Found)),
                        None => Ok(PollOutcome::Unauthorized),
                    });
                let _ = reply.send(outcome.map_err(|error| error.to_string()));
            })
        })
        .collect();
    (sender, workers)
}

async fn run<F, Fut>(name: &str, round: usize, count: usize, fetch: F)
where
    F: Fn(Arc<Request>) -> Fut,
    Fut: std::future::Future<Output = Reply> + Send + 'static,
{
    let mut tasks = JoinSet::new();
    let start = Arc::new(OnceLock::<Instant>::new());
    for index in 1..=count {
        let request = Arc::new(Request::new(index));
        let start = Arc::clone(&start);
        let reply = fetch(Arc::clone(&request));
        tasks.spawn(async move {
            let reply = reply.await;
            let latency = start.get().unwrap().elapsed();
            (latency, reply.and_then(|outcome| request.validate(outcome)))
        });
    }
    // Both paths start with all logical callers ready on the same executor turn.
    start.set(Instant::now()).unwrap();

    let mut latencies = Vec::with_capacity(count);
    let mut errors = 0;
    let mut first_error = None;
    while let Some(joined) = tasks.join_next().await {
        let (latency, result) = joined.unwrap();
        latencies.push(latency);
        if let Err(error) = result {
            errors += 1;
            first_error.get_or_insert(error);
        }
    }
    latencies.sort_unstable();
    assert_eq!(latencies.len(), count);
    let percentile_ms = |percent: usize| {
        let rank = (count * percent).div_ceil(100);
        latencies[rank - 1].as_secs_f64() * 1_000.0
    };
    let wall = latencies[count - 1].as_secs_f64();
    println!(
        "{name} round={round} users={count} p50={:.3}ms p95={:.3}ms p99={:.3}ms \
         wall={:.3}s throughput={:.0}/s errors={errors}",
        percentile_ms(50),
        percentile_ms(95),
        percentile_ms(99),
        wall,
        (count - errors) as f64 / wall,
    );
    assert_eq!(errors, 0, "first failure: {first_error:?}");
}

#[test]
#[ignore = "release capacity benchmark; requires a dedicated empty PostgreSQL database"]
fn owner_status_poll_capacity() {
    let url =
        std::env::var("CODENEXUS_TEST_DATABASE_URL").expect("set CODENEXUS_TEST_DATABASE_URL");
    seed(&url);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    if std::env::var("CODENEXUS_BENCH_POLL_SWEEP").as_deref() == Ok("1") {
        for workers in [1, 2] {
            for coalesce_us in [0, 100, 250] {
                compare(
                    &url,
                    &runtime,
                    PollConfig {
                        workers,
                        queue_capacity: QUEUE_CAPACITY,
                        batch_size: 512,
                        coalesce_for: Duration::from_micros(coalesce_us),
                    },
                    false,
                );
            }
        }
    } else if std::env::var("CODENEXUS_BENCH_POLL_300").as_deref() == Ok("1") {
        compare(
            &url,
            &runtime,
            PollConfig {
                workers: 2,
                queue_capacity: QUEUE_CAPACITY,
                batch_size: 512,
                coalesce_for: Duration::ZERO,
            },
            false,
        );
    } else {
        compare(
            &url,
            &runtime,
            PollConfig {
                workers: WORKERS,
                queue_capacity: QUEUE_CAPACITY,
                batch_size: 256,
                coalesce_for: Duration::from_millis(1),
            },
            true,
        );
    }
}

fn compare(url: &str, runtime: &tokio::runtime::Runtime, config: PollConfig, large: bool) {
    println!("poll config: {config:?}");
    let (sender, workers) = baseline(url, config.workers);
    let dispatcher = Arc::new(PollDispatcher::new(url, config).unwrap());
    runtime.block_on(async {
        let baseline = |request| {
            let sender = sender.clone();
            async move {
                let (reply, result) = oneshot::channel();
                sender
                    .try_send((request, reply))
                    .map_err(|error| error.to_string())?;
                result.await.map_err(|error| error.to_string())?
            }
        };
        let candidate = |request: Arc<Request>| {
            let dispatcher = Arc::clone(&dispatcher);
            async move {
                dispatcher
                    .submit(&request.token, &request.submission)
                    .map_err(|error| error.to_string())?
                    .await
                    .map_err(|error| error.to_string())?
                    .map_err(|error| error.to_string())
            }
        };
        run("baseline warmup", 0, SMALL, baseline).await;
        run("candidate warmup", 0, SMALL, candidate).await;
        for round in 1..=3 {
            if round % 2 == 1 {
                run("baseline", round, SMALL, baseline).await;
                run("candidate", round, SMALL, candidate).await;
            } else {
                run("candidate", round, SMALL, candidate).await;
                run("baseline", round, SMALL, baseline).await;
            }
        }
        if large {
            run("candidate", 1, LARGE, candidate).await;
            run("baseline", 1, LARGE, baseline).await;
        }
    });
    println!("candidate stats: {:?}", dispatcher.stats());
    drop(sender);
    for worker in workers {
        worker.join().unwrap();
    }
}
