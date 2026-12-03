use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

use codenexus_core::ide::{submit, AuthorizedProblem, JobReceipt, Language};
use codenexus_core::identity::Role;
use codenexus_core::judging::SubmissionContext;
use codenexus_core::runtime::store::Store;
use codenexus_core::runtime::RunResult;
use postgres::{Client, NoTls};

struct TestFiles(std::path::PathBuf);

impl Drop for TestFiles {
    fn drop(&mut self) {
        for name in ["input.txt", "expected.txt", "activation.json"] {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

#[test]
#[ignore = "requires synthetic UOJ source, a dedicated empty PostgreSQL database, and a Python Docker image"]
fn uoj_activation_online_practice() {
    let url = env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let image = env::var("CODENEXUS_PYTHON_IMAGE").unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut store = Store::connect(&url).expect("connect to test PostgreSQL");
    store.init().unwrap();
    let mut database = Client::connect(&url, NoTls).expect("connect to test PostgreSQL");
    let empty: bool = database
        .query_one(
            "SELECT to_regnamespace('codenexus_uoj_history') IS NULL
            AND NOT EXISTS (SELECT FROM public.codenexus_v2_accounts)
            AND NOT EXISTS (SELECT FROM public.codenexus_v2_problem_versions)
            AND NOT EXISTS (SELECT FROM public.codenexus_v2_submissions)",
            &[],
        )
        .unwrap()
        .get(0);
    assert!(empty, "test requires a dedicated empty PostgreSQL database");

    let python = |script: &str, args: &[&str]| {
        let output = Command::new("python3")
            .current_dir(root)
            .arg(script)
            .args(args)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("PGDATABASE", &url)
            .output()
            .expect("run UOJ CLI");
        assert!(
            output.status.success(),
            "{script} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    for mode in ["import", "verify"] {
        let report = python("scripts/uoj_import.py", &[mode, "--instance", "fixture"]);
        assert_eq!(report["counts"], report["target_counts"]);
        assert_eq!(report["counts"]["submissions"], 4);
    }

    let dir = env::temp_dir().join(format!("codenexus-uoj-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let files = TestFiles(dir);
    fs::write(files.0.join("input.txt"), "1\n2\n").unwrap();
    fs::write(files.0.join("expected.txt"), "7\n8\n").unwrap();
    let mapping = files.0.join("activation.json");
    fs::write(
        &mapping,
        r#"{
      "instance": "fixture",
      "accounts": [{"source": "fixture_ada", "id": "uoj-ada", "role": "student"}],
      "problems": [{
        "source": 101, "id": "uoj-seven", "revision": "r1", "publish": true,
        "cases": [{"input": "input.txt", "expected": "expected.txt"}]
      }]
    }"#,
    )
    .unwrap();
    let activate = || python("scripts/uoj_activate.py", &[mapping.to_str().unwrap()]);
    activate();
    assert!(store
        .open_session("uoj-ada", "activation-test-password")
        .is_err());
    store
        .reset_account_password("uoj-ada", "activation-test-password")
        .unwrap();
    assert!(store
        .open_session("uoj-ada", "activation-test-password")
        .is_err());
    store.set_account_enabled("uoj-ada", true).unwrap();
    let session = store
        .open_session("uoj-ada", "activation-test-password")
        .unwrap();
    assert_eq!(session.principal.role(), Role::Student);
    assert_eq!(store.public_solved_count(&session.principal).unwrap(), 0);

    activate();
    assert!(store.session_principal(&session.token).unwrap().is_some());
    assert!(store
        .open_session("uoj-ada", "activation-test-password")
        .is_ok());
    let problem = AuthorizedProblem::new(
        "uoj-seven".into(),
        "r1".into(),
        SubmissionContext::PublicPractice,
        [Language::Python3],
        [],
    )
    .unwrap();
    let formal = submit(
        &session.principal,
        &problem,
        JobReceipt::new("uoj-new-ac".into(), 42).unwrap(),
        Language::Python3,
        "print(int(input()) + 6)\nprint(int(input()) + 6)".into(),
    )
    .unwrap();
    store.enqueue(&formal).unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_codenexus-worker"))
        .arg("--once")
        .env("CODENEXUS_DATABASE_URL", &url)
        .env("CODENEXUS_PYTHON_IMAGE", image)
        .status()
        .expect("run actual Python worker");
    assert!(status.success());
    let result = store
        .status(&session.principal, "uoj-new-ac")
        .unwrap()
        .unwrap();
    assert_eq!(result.result, Some(RunResult::Accepted));
    assert_eq!(result.score_basis_points, Some(10_000));
    assert_eq!(store.public_solved_count(&session.principal).unwrap(), 1);
    python(
        "scripts/uoj_import.py",
        &["verify", "--instance", "fixture"],
    );
}
