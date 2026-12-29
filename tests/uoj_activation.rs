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
    let large_text = "1234567890\n".repeat(8192);
    fs::write(files.0.join("input.txt"), &large_text).unwrap();
    fs::write(files.0.join("expected.txt"), &large_text).unwrap();
    let mapping = files.0.join("activation.json");
    let mut activation: serde_json::Value = serde_json::from_str(
        r#"{
      "instance": "fixture",
      "accounts": [{"source": "fixture_ada", "id": "uoj-ada", "role": "student"},
                   {"source": "fixture_lin", "id": "uoj-lin", "role": "student"}],
      "problems": [{
        "source": 101, "id": "uoj-seven", "revision": "r1", "publish": true, "catalog": true,
        "cases": [{"input": "input.txt", "expected": "expected.txt"}]
      }]
    }"#,
    )
    .unwrap();
    activation["problems"][0]["cases"] =
        serde_json::Value::Array(vec![activation["problems"][0]["cases"][0].clone(); 17]);
    fs::write(&mapping, serde_json::to_vec(&activation).unwrap()).unwrap();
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
        .login_session("uoj-ada", "activation-test-password", Some("ada-personal"))
        .unwrap();
    assert_eq!(session.principal.role(), Role::Student);
    assert_eq!(store.public_solved_count(&session.principal).unwrap(), 0);

    activate();
    assert!(store.session_principal(&session.token).unwrap().is_some());
    assert!(store.open_session("uoj-ada", "ada-personal").is_ok());
    let visible = store.public_problem("uoj-seven").unwrap().unwrap();
    assert_eq!(visible.statement, "Print 7.");
    assert_eq!(visible.samples, serde_json::json!([]));
    let history = store
        .legacy_history(&session.principal, "fixture", None, 1)
        .unwrap();
    assert_eq!(history[0].source_id, 303);
    let next = store
        .legacy_history(&session.principal, "fixture", Some(303), 10)
        .unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].source_id, 302);
    assert_eq!(next[0].source_score, Some(100));
    store
        .reset_account_password("uoj-lin", "another-test-password")
        .unwrap();
    store.set_account_enabled("uoj-lin", true).unwrap();
    let lin = store
        .login_session("uoj-lin", "another-test-password", Some("lin-personal"))
        .unwrap();
    let other = store
        .legacy_history(&lin.principal, "fixture", None, 10)
        .unwrap();
    assert_eq!(other.len(), 1);
    assert_eq!((other[0].source_id, other[0].source_score), (301, Some(0)));
    // Two reviewed legacy ACs for the same public problem contribute one solve.
    let evidence = |ids: &[u32]| {
        fs::write(
            &mapping,
            serde_json::json!({"instance":"fixture",
        "accounts":[], "problems":[], "confirmed_public_ac":ids})
            .to_string(),
        )
        .unwrap()
    };
    evidence(&[302, 301]);
    let invalid = Command::new("python3")
        .current_dir(root)
        .arg("scripts/uoj_activate.py")
        .arg(&mapping)
        .env("PGDATABASE", &url)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    assert_eq!(store.public_solved_count(&session.principal).unwrap(), 0);
    evidence(&[302, 303]);
    activate();
    activate();
    assert_eq!(store.public_solved_count(&session.principal).unwrap(), 1);
    assert_eq!(store.public_solved_count(&lin.principal).unwrap(), 0);
    use codenexus_core::runtime::store::{CatalogFilter, PracticeProgress};
    let progress = |state| CatalogFilter {
        progress: Some(state),
        ..CatalogFilter::default()
    };
    assert_eq!(
        store
            .public_catalog(&session.principal, &progress(PracticeProgress::Solved), 5)
            .unwrap()
            .problems
            .len(),
        1
    );
    assert!(store
        .public_catalog(
            &session.principal,
            &progress(PracticeProgress::Unattempted),
            5
        )
        .unwrap()
        .problems
        .is_empty());
    assert_eq!(
        store
            .public_catalog(&lin.principal, &progress(PracticeProgress::Unattempted), 5)
            .unwrap()
            .problems
            .len(),
        1
    );
    let problem = AuthorizedProblem::new(
        visible.entry.problem_id,
        visible.entry.revision,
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
        "import sys\nsys.stdout.write(sys.stdin.read())".into(),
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
    let source = store
        .own_submission_source(&session.principal, "uoj-new-ac")
        .unwrap()
        .unwrap();
    assert_eq!(source.source, formal.source());
    assert!(store
        .own_submission_source(&lin.principal, "uoj-new-ac")
        .unwrap()
        .is_none());
    assert_eq!(store.public_solved_count(&session.principal).unwrap(), 1);
    database
        .execute(
            "DELETE FROM public.codenexus_v2_public_catalog WHERE problem_id=$1",
            &[&"uoj-seven"],
        )
        .unwrap();
    assert!(store
        .legacy_history(&session.principal, "fixture", None, 10)
        .unwrap()
        .is_empty());
    assert_eq!(store.public_solved_count(&session.principal).unwrap(), 0);
    python(
        "scripts/uoj_import.py",
        &["verify", "--instance", "fixture"],
    );
}
