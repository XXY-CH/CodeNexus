use std::io::{self, Read, Write};
use std::process::{Command, Stdio};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use codenexus_core::identity::Role;
use codenexus_core::progression::Difficulty;
use codenexus_core::runtime::poll::{PollConfig, PollDispatcher, PollOutcome};
use codenexus_core::runtime::store::{PracticeInput, PracticeReceipt, PublicProblem, Store};
use codenexus_core::runtime::TestCase;
use postgres::{Client, NoTls};
use sha2::{Digest, Sha256};

const PEPPER: &str = "CODENEXUS_SESSION_PEPPER";
const STEP: &str = "CODENEXUS_TEST_SESSION_MIGRATION_STEP";
const TEST: &str = "pepper_migration_preserves_session_access_and_revocation";
const OWNER: &str = "session-owner";
const PASSWORD: &str = "test password";

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn pepper_migration_preserves_session_access_and_revocation() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    match std::env::var(STEP).as_deref() {
        Ok("issue") => {
            let token = issue_legacy_session(&url);
            run_peppered_process(&token);
        }
        Ok("migrate") => check_pepper_migration(&url),
        _ => {
            let issue = subprocess()
                .env(STEP, "issue")
                .env_remove(PEPPER)
                .output()
                .unwrap();
            assert!(
                issue.status.success(),
                "session migration fixture failed: {}",
                String::from_utf8_lossy(&issue.stderr)
            );
        }
    }
}

fn subprocess() -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--ignored", "--exact", TEST, "--nocapture"]);
    command
}

fn run_peppered_process(legacy_token: &str) {
    let mut migration = subprocess()
        .env(STEP, "migrate")
        .env(PEPPER, "integration fixture pepper")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    migration
        .stdin
        .take()
        .unwrap()
        .write_all(legacy_token.as_bytes())
        .unwrap();
    let outcome = migration.wait_with_output().unwrap();
    assert!(
        outcome.status.success(),
        "pepper migration failed: {}",
        String::from_utf8_lossy(&outcome.stderr)
    );
}

fn issue_legacy_session(url: &str) -> String {
    let mut store = Store::connect(url).unwrap();
    store.init().unwrap();
    store
        .create_account(OWNER, Role::Student, PASSWORD)
        .unwrap();
    store
        .publish(
            "pepper-problem",
            "r1",
            &[TestCase {
                input: String::new(),
                expected: "42\n".into(),
            }],
        )
        .unwrap();
    store
        .publish_public_problem(PublicProblem {
            problem_id: "pepper-problem",
            revision: "r1",
            title: "Test Problem",
            statement: "Print 42.",
            difficulty: Difficulty::Introductory,
            tags: &[],
            samples: &[],
        })
        .unwrap();
    let token = store.open_session(OWNER, PASSWORD).unwrap().token;
    let receipts = store
        .submit_practice_batch(&[(&token, &input("before-pepper"))])
        .unwrap();
    let [Some(PracticeReceipt::Queued(id))] = receipts.as_slice() else {
        panic!("expected one queued submission before enabling pepper");
    };
    assert!(matches!(
        store.status_batch(&[(&token, id)]).unwrap().as_slice(),
        [PollOutcome::Found(_)]
    ));
    token
}

fn input(request_id: &str) -> PracticeInput {
    PracticeInput {
        problem_id: "pepper-problem".into(),
        revision: "r1".into(),
        request_id: request_id.into(),
        language: "python3".into(),
        source: "print(42)".into(),
    }
}

fn check_pepper_migration(url: &str) {
    let mut legacy = String::new();
    io::stdin().read_to_string(&mut legacy).unwrap();
    let mut store = Store::connect(url).unwrap();
    assert_eq!(
        store.session_principal(&legacy).unwrap().unwrap().id(),
        OWNER
    );
    let new = store.open_session(OWNER, PASSWORD).unwrap().token;
    assert_eq!(store.session_principal(&new).unwrap().unwrap().id(), OWNER);
    let old_input = input("legacy");
    let new_input = input("peppered");
    let rows = store
        .submit_practice_batch(&[
            (&legacy, &old_input),
            (&new, &new_input),
            ("invalid", &old_input),
        ])
        .unwrap();
    let [Some(PracticeReceipt::Queued(old_id)), Some(PracticeReceipt::Queued(new_id)), None] =
        rows.as_slice()
    else {
        panic!("expected two queued submissions followed by an unauthorized request");
    };
    assert_ne!(old_id, new_id);
    let statuses = store
        .status_batch(&[(&legacy, old_id), (&new, new_id), ("invalid", old_id)])
        .unwrap();
    assert!(matches!(
        statuses.as_slice(),
        [PollOutcome::Found(old), PollOutcome::Found(new), PollOutcome::Unauthorized]
            if old.submission_id == *old_id && new.submission_id == *new_id
    ));

    // Both digests may match without duplicating a write or its receipt.
    let mut database = Client::connect(url, NoTls).unwrap();
    let raw = URL_SAFE_NO_PAD.decode(&new).unwrap();
    let digest: &[u8] = &Sha256::digest(raw);
    database
        .execute(
            "INSERT INTO public.codenexus_v2_sessions (token_digest, account_id, expires_at)
             VALUES ($1, $2, statement_timestamp() + INTERVAL '1 hour')",
            &[&digest, &OWNER],
        )
        .unwrap();
    let third_input = input("both-digests");
    let replay = store
        .submit_practice_batch(&[(&new, &third_input), (&new, &third_input)])
        .unwrap();
    assert!(matches!(
        replay.as_slice(),
        [Some(PracticeReceipt::Queued(first)), Some(PracticeReceipt::Queued(second))] if first == second
    ));
    assert!(matches!(
        store.status_batch(&[(&new, new_id)]).unwrap().as_slice(),
        [PollOutcome::Found(status)] if status.submission_id == *new_id
    ));
    let poll = PollDispatcher::new(url, PollConfig::default()).unwrap();
    assert!(matches!(
        poll.submit(&legacy, old_id)
            .unwrap()
            .blocking_recv()
            .unwrap()
            .unwrap(),
        PollOutcome::Found(status) if status.submission_id == *old_id
    ));

    store.close_session(&legacy).unwrap();
    store.close_session(&new).unwrap();
    assert!(store.session_principal(&legacy).unwrap().is_none());
    assert!(store.session_principal(&new).unwrap().is_none());
    let statuses = store
        .status_batch(&[(&legacy, old_id), (&new, new_id)])
        .unwrap();
    assert!(matches!(
        statuses.as_slice(),
        [PollOutcome::Unauthorized, PollOutcome::Unauthorized]
    ));
    assert!(matches!(
        poll.submit(&legacy, old_id)
            .unwrap()
            .blocking_recv()
            .unwrap()
            .unwrap(),
        PollOutcome::Unauthorized
    ));
    assert!(matches!(
        store
            .submit_practice_batch(&[(&legacy, &old_input), (&new, &new_input)])
            .unwrap()
            .as_slice(),
        [None, None]
    ));
}
