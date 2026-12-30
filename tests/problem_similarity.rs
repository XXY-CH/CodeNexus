use std::{
    net::TcpListener,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

use codenexus_core::{
    identity::Role,
    progression::Difficulty,
    runtime::{
        store::{catalog::ProblemPublication, PublicProblem, Store},
        TestCase,
    },
};
use reqwest::blocking::Client;
use serde_json::{json, Value};

const SOLUTION: &str = r#"
def score(values):
    total = 0
    largest = 0
    for i in range(len(values)):
        current = values[i] * 2
        if current > largest:
            largest += current
        total += current - largest
    return total + largest
"#;

struct Web(Child);

impl Drop for Web {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn teacher_similarity_http_preserves_version_privacy() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    let make_session = |store: &mut Store, id, role| {
        let password = "similarity integration example";
        store.create_account(id, role, password).unwrap();
        store.open_session(id, password).unwrap()
    };
    let author = make_session(&mut store, "similarity-author", Role::Teacher);
    let other = make_session(&mut store, "similarity-other", Role::Teacher);
    let student = make_session(&mut store, "similarity-student", Role::Student);
    let cases = [TestCase {
        input: "1".into(),
        expected: "2".into(),
    }];
    for (problem_id, revision) in [("left", "v1"), ("left", "v2"), ("right", "v1")] {
        store
            .save_problem_draft(
                &author.principal,
                PublicProblem {
                    problem_id,
                    revision,
                    title: "Synthetic problem",
                    statement: "Produce a value from a sequence.",
                    difficulty: Difficulty::Basic,
                    tags: &["math"],
                    samples: &[],
                },
                &cases,
            )
            .unwrap();
    }
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let base = format!("http://{addr}");
    let web_bin = std::env::var_os("CODENEXUS_WEB_BIN")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            let exe = std::env::current_exe().expect("test executable path");
            let profile_dir = exe
                .parent()
                .and_then(|deps| deps.parent())
                .expect("target profile directory");
            let candidate =
                profile_dir.join(format!("codenexus-web{}", std::env::consts::EXE_SUFFIX));
            if !candidate.is_file() {
                let mut build = Command::new("cargo");
                build.args(["build", "--bin", "codenexus-web"]);
                if profile_dir
                    .file_name()
                    .is_some_and(|name| name == "release")
                {
                    build.arg("--release");
                }
                assert!(build.status().expect("build codenexus-web").success());
            }
            candidate
        });
    let mut web = Web(Command::new(web_bin)
        .env("CODENEXUS_WEB_BIND", addr.to_string())
        .env("CODENEXUS_WEB_ORIGIN", &base)
        .env("CODENEXUS_DATABASE_URL", &url)
        .spawn()
        .unwrap());
    let http = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let path = "/v2/teacher/problems/left/revisions/v1/reference-solutions";
    let get = |path: &str, token: &str| {
        http.get(format!("{base}{path}"))
            .bearer_auth(token)
            .send()
            .unwrap()
    };
    let put = |path: &str, token: &str, body: &Value| {
        http.put(format!("{base}{path}"))
            .bearer_auth(token)
            .json(body)
            .send()
            .unwrap()
    };
    let compare = |token: &str, body: &Value| {
        http.post(format!("{base}/v2/teacher/problems/similarity"))
            .bearer_auth(token)
            .json(body)
            .send()
            .unwrap()
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while http
        .get(format!("{base}/v2/browser/bootstrap"))
        .send()
        .is_err()
    {
        assert!(web.0.try_wait().unwrap().is_none(), "web server exited");
        assert!(Instant::now() < deadline, "web server did not start");
        thread::sleep(Duration::from_millis(20));
    }
    let reference = |source: &str| json!({"language": "python3", "source": source});
    let payload = json!({"references": [reference(SOLUTION)]});
    assert_eq!(get(path, &student.token).status(), 403);
    assert_eq!(get(path, &other.token).status(), 404);
    assert_eq!(
        put(
            path,
            &author.token,
            &json!({"references": vec![reference(SOLUTION); 5]})
        )
        .status(),
        400
    );
    assert_eq!(
        put(
            path,
            &author.token,
            &json!({"references": [reference(&"x".repeat(65537))]})
        )
        .status(),
        400
    );
    assert_eq!(put(path, &author.token, &payload).status(), 204);
    let response = get(path, &author.token);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.json::<Value>().unwrap(), payload);
    assert_eq!(
        get(
            "/v2/teacher/problems/left/revisions/v2/reference-solutions",
            &author.token
        )
        .json::<Value>()
        .unwrap(),
        json!({"references": []})
    );
    let renamed = SOLUTION
        .replace("values", "items")
        .replace("current", "element");
    let right_path = "/v2/teacher/problems/right/revisions/v1/reference-solutions";
    assert_eq!(
        put(
            right_path,
            &author.token,
            &json!({"references":[reference(&renamed)]})
        )
        .status(),
        204
    );
    let keys = json!({
        "left": {"problem_id":"left", "revision":"v1"},
        "right": {"problem_id":"right", "revision":"v1"}
    });
    assert_eq!(compare(&other.token, &keys).status(), 404);
    assert_eq!(compare(&student.token, &keys).status(), 403);
    assert_eq!(
        compare(&author.token, &keys).json::<Value>().unwrap()["status"],
        "structural_candidate"
    );

    for id in ["left", "right"] {
        store
            .publish_problem_draft(&author.principal, id, "v1", ProblemPublication::PublicNow)
            .unwrap();
    }
    assert_eq!(get(path, &author.token).json::<Value>().unwrap(), payload);
    assert_eq!(get(path, &other.token).status(), 404);
    assert_eq!(
        put(path, &other.token, &json!({"references": []})).status(),
        404
    );
    let mut supplied = keys.clone();
    supplied["left_references"] = json!([reference(SOLUTION)]);
    let evidence = compare(&other.token, &supplied).json::<Value>().unwrap();
    assert_eq!(evidence["right_references"], json!([]));
    assert_eq!(evidence["best_match"], Value::Null);
    supplied["right_references"] = json!([reference(&renamed)]);
    let evidence = compare(&other.token, &supplied).json::<Value>().unwrap();
    assert_eq!(evidence["status"], "structural_candidate");
    assert_eq!(evidence["best_match"]["linked_coverage"], 1.0);
    assert!(!evidence.to_string().contains("source"));

    // Same sequence scan, different arithmetic and branch predicate.
    let distinct = SOLUTION
        .replace("* 2", "+ 2")
        .replace("> largest", "< largest")
        .replace("current - largest", "largest - total");
    supplied["right_references"] = json!([reference(&distinct)]);
    let evidence = compare(&other.token, &supplied).json::<Value>().unwrap();
    assert_eq!(evidence["status"], "weak_evidence");
    assert_eq!(evidence["comparable_pairs"], 1);

    assert_eq!(
        put(path, &author.token, &json!({"references": []})).status(),
        204
    );
    assert_eq!(
        get(path, &author.token).json::<Value>().unwrap(),
        json!({"references": []})
    );
}
