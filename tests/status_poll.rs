use std::time::{Duration, Instant};

use codenexus_core::identity::Role;
use codenexus_core::runtime::poll::{PollConfig, PollDispatcher, PollError, PollOutcome};
use codenexus_core::runtime::store::Store;
use codenexus_core::runtime::{RunResult, TestCase};
use postgres::{Client, NoTls};

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn owner_status_poll_checks_sessions_and_drains_a_bounded_queue() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    for (id, role) in [
        ("poll-owner", Role::Student),
        ("poll-other", Role::Teacher),
        ("poll-disabled", Role::Student),
    ] {
        store.create_account(id, role, "poll-password").unwrap();
    }
    let open = |store: &mut Store, id| store.open_session(id, "poll-password").unwrap().token;
    let owner = open(&mut store, "poll-owner");
    let revoked = open(&mut store, "poll-owner");
    let other = open(&mut store, "poll-other");
    let expired = open(&mut store, "poll-other");
    let disabled = open(&mut store, "poll-disabled");
    store
        .publish(
            "poll-problem",
            "r1",
            &[TestCase {
                input: "".into(),
                expected: "".into(),
            }],
        )
        .unwrap();
    let mut admin = Client::connect(&url, NoTls).unwrap();
    admin
        .batch_execute(
            "
        UPDATE public.codenexus_v2_sessions SET expires_at = now() - interval '1 second'
        WHERE account_id = 'poll-other';
        UPDATE public.codenexus_v2_accounts SET enabled = false WHERE id = 'poll-disabled';
        INSERT INTO public.codenexus_v2_submissions
            (id, learner_id, problem_id, revision, received_at, source, language)
        VALUES ('poll-py', 'poll-owner', 'poll-problem', 'r1', 1, '', 'python3'),
               ('poll-cpp', 'poll-owner', 'poll-problem', 'r1', 1, '', 'cpp');
        INSERT INTO public.codenexus_v2_tasks (submission_id, attempt, lease_until)
        VALUES ('poll-py', 1, now() + interval '1 hour');
        INSERT INTO public.codenexus_v2_cpp_tasks (submission_id, attempt, result)
        VALUES ('poll-cpp', 1, '\"accepted\"');
    ",
        )
        .unwrap();
    assert!(matches!(
        store.status_batch(&[(&other, "poll-py")]).unwrap()[0],
        PollOutcome::Unauthorized
    ));
    let other = open(&mut store, "poll-other");
    let batch = store
        .status_batch(&[
            (&owner, "poll-py"),
            (&other, "poll-cpp"),
            (&owner, "poll-cpp"),
            (&owner, "poll-missing"),
            ("bad-token", "poll-cpp"),
            (&disabled, "poll-cpp"),
            (&expired, "poll-cpp"),
            (&owner, "poll-py"),
            (&owner, "invalid\0id"),
        ])
        .unwrap();
    assert!(
        matches!(&batch[0], PollOutcome::Found(s) if s.state == "running" && s.result.is_none())
    );
    assert!(matches!(&batch[1], PollOutcome::NotFound));
    assert!(
        matches!(&batch[2], PollOutcome::Found(s) if s.state == "finished"
        && s.result == Some(RunResult::Accepted) && s.score_basis_points == Some(10000))
    );
    assert!(matches!(&batch[3], PollOutcome::NotFound));
    for outcome in &batch[4..=6] {
        assert!(matches!(outcome, PollOutcome::Unauthorized));
    }
    assert!(matches!(&batch[7], PollOutcome::Found(s) if s.submission_id == "poll-py"));
    assert!(matches!(&batch[8], PollOutcome::NotFound));
    assert_eq!(batch.len(), 9);

    let poll = PollDispatcher::new(
        &url,
        PollConfig {
            workers: 1,
            queue_capacity: 2,
            batch_size: 2,
            coalesce_for: Duration::ZERO,
        },
    )
    .unwrap();
    let first = poll
        .submit(&revoked, "poll-py")
        .unwrap()
        .blocking_recv()
        .unwrap()
        .unwrap();
    assert!(matches!(first, PollOutcome::Found(_)));
    store.close_session(&revoked).unwrap();

    let mut locked = admin.transaction().unwrap();
    locked
        .batch_execute("LOCK TABLE public.codenexus_v2_sessions IN ACCESS EXCLUSIVE MODE")
        .unwrap();
    let revoked = poll.submit(&revoked, "poll-py").unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while poll.stats().batches < 2 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    let cpp = poll.submit(&owner, "poll-cpp").unwrap();
    let foreign = poll.submit(&other, "poll-cpp").unwrap();
    assert!(matches!(
        poll.submit(&owner, "poll-py"),
        Err(PollError::Overloaded)
    ));
    poll.close();
    assert!(matches!(
        poll.submit(&owner, "poll-py"),
        Err(PollError::Closed)
    ));
    locked.commit().unwrap();
    drop(poll);
    assert!(matches!(
        revoked.blocking_recv().unwrap().unwrap(),
        PollOutcome::Unauthorized
    ));
    assert!(matches!(
        cpp.blocking_recv().unwrap().unwrap(),
        PollOutcome::Found(_)
    ));
    assert!(matches!(
        foreign.blocking_recv().unwrap().unwrap(),
        PollOutcome::NotFound
    ));
}
