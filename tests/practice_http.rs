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
}
