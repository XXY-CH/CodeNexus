//! Invoked in a disposable database by scripts/verify_personal_http.py.
use std::process::Command;

use codenexus_core::{
    ide::PublicSample,
    identity::Role,
    progression::Difficulty,
    runtime::{
        store::{PublicProblem, Store},
        TestCase,
    },
};
use reqwest::blocking::Client;
use serde_json::{json, Value};

#[test]
#[ignore = "requires a dedicated database, running HTTP service and local Python image"]
fn practice_http_to_real_result() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let base = std::env::var("CODENEXUS_TEST_HTTP").unwrap();
    let mut store = Store::connect(&url).unwrap();
    let http = Client::builder().no_proxy().build().unwrap();
    store
        .create_account("practice-user", Role::Student, "practice-example")
        .unwrap();
    store
        .publish(
            "plus-one",
            "v1",
            &[TestCase {
                input: "10\n".to_owned(),
                expected: "11\n".to_owned(),
            }],
        )
        .unwrap();
    let login = |password| {
        http.post(format!("{base}/v2/sessions"))
            .json(&json!({"id":"practice-user","password":password}))
            .send()
            .unwrap()
    };
    assert_eq!(login("incorrect").status(), 401);
    let token = login("practice-example")
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();
    let get = |path: &str| {
        http.get(format!("{base}{path}"))
            .bearer_auth(&token)
            .send()
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .unwrap()
    };
    let post = |body: &Value| {
        http.post(format!("{base}/v2/practice/submissions"))
            .bearer_auth(&token)
            .json(body)
            .send()
            .unwrap()
    };
    let input = json!({"problem_id":"plus-one","revision":"v1","language":"python3","source":"print(int(input())+1)","request_id":"attempt-1"});
    assert_eq!(post(&input).status(), 404);
    store
        .publish_public_problem(PublicProblem {
            problem_id: "plus-one",
            revision: "v1",
            title: "加一",
            statement: "输出输入的整数加一。",
            difficulty: Difficulty::Introductory,
            tags: &["math"],
            samples: &[PublicSample::new("demo".into(), "1".into(), "2".into()).unwrap()],
        })
        .unwrap();
    assert_eq!(
        get("/v2/problems?id=plus-one")["problems"][0]["title"],
        "加一"
    );
    assert_eq!(get("/v2/problems/plus-one")["samples"][0]["expected"], "2");
    let id = std::thread::scope(|scope| {
        let send = || {
            let response = post(&input);
            assert_eq!(response.status(), 202);
            response.json::<Value>().unwrap()["submission_id"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let first = scope.spawn(send);
        let second = send();
        assert_eq!(first.join().unwrap(), second);
        second
    });
    let mut changed = input.clone();
    changed["source"] = json!("print(0)");
    assert_eq!(post(&changed).status(), 409);
    let mut invalid = input.clone();
    invalid["language"] = json!("invalid");
    assert_eq!(post(&invalid).status(), 400);
    let path = format!("/v2/submissions/{id}/status");
    assert_eq!(get("/v2/problems?solved=true")["problems"], json!([]));
    assert_eq!(get(&path)["state"], "queued");
    assert!(Command::new(env!("CARGO_BIN_EXE_codenexus-worker"))
        .arg("--once")
        .env("CODENEXUS_DATABASE_URL", url)
        .env_remove("CODENEXUS_CPP_IMAGE")
        .status()
        .unwrap()
        .success());
    assert_eq!(get(&path)["result"], "accepted");
    let history = get("/v2/me/submissions");
    assert_eq!(history["entries"].as_array().unwrap().len(), 1);
    assert_eq!(history["entries"][0]["submission_id"], id);
    assert_eq!(get("/v2/me/profile")["public_solved"], 1);
    assert_eq!(
        get("/v2/problems?solved=true")["problems"][0]["problem_id"],
        "plus-one"
    );
    assert_eq!(get("/v2/problems?solved=false")["problems"], json!([]));
    verify_mixed_batch(&mut store, &token, &id);
}

fn verify_mixed_batch(store: &mut Store, token: &str, old_id: &str) {
    use codenexus_core::{
        ide::Language,
        runtime::store::{PracticeInput, PracticeReceipt},
    };
    use PracticeReceipt::*;
    let input = |key: &str, language: &str, source: &str| PracticeInput {
        problem_id: "plus-one".into(),
        revision: "v1".into(),
        request_id: key.into(),
        language: language.into(),
        source: source.into(),
    };
    let replay = input("attempt-1", "python3", "print(int(input())+1)");
    let cpp = input("new-cpp", "cpp", "int main() {}");
    let changed = input("new-cpp", "python3", "print(1)");
    let invalid = input("nul\0key", "python3", "print(2)");
    let missing = PracticeInput {
        revision: "missing".into(),
        ..input("missing", "cpp", "x")
    };
    let principal = store.session_principal(token).unwrap().unwrap();
    let old = store
        .submit_public_practice(
            &principal,
            "plus-one",
            "v1",
            "attempt-1",
            Language::Python3,
            &replay.source,
        )
        .unwrap();
    assert!(matches!(old,Queued(ref id) if id==old_id));
    let results = store
        .submit_practice_batch(&[
            (token, &cpp),
            (token, &cpp),
            (token, &changed),
            (token, &replay),
            ("invalid-session", &invalid),
            (token, &invalid),
            (token, &missing),
        ])
        .unwrap();
    assert!(
        matches!(results.as_slice(), [Some(Queued(first)),Some(Queued(second)),Some(Conflict),Some(Queued(retry)),None,Some(Invalid),Some(Unpublished)] if first==second && retry==old_id)
    );
    let claim = store.claim_for(Language::Cpp, 30).unwrap().unwrap();
    assert!(matches!(&results[0],Some(Queued(id)) if id==&claim.submission_id));
    assert_eq!(claim.source, cpp.source);
    assert!(store.claim_for(Language::Cpp, 30).unwrap().is_none());
}
