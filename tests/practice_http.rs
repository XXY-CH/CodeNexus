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
#[ignore = "requires a dedicated database and running status service"]
fn reset_blocks_direct_status_until_first_login() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let base = std::env::var("CODENEXUS_TEST_HTTP").unwrap();
    let mut store = Store::connect(&url).unwrap();
    let http = Client::builder().no_proxy().build().unwrap();
    let id = "first-login-http";
    store.create_account(id, Role::Student, "original").unwrap();
    let old = store.open_session(id, "original").unwrap();
    store.reset_account_password(id, "temporary").unwrap();
    let login = |body: Value| {
        http.post(format!("{base}/v2/sessions"))
            .json(&body)
            .send()
            .unwrap()
    };
    let pending = login(json!({"id":id, "password":"temporary"}));
    assert_eq!(pending.status(), 409);
    assert_eq!(
        pending.json::<Value>().unwrap(),
        json!({"error":"password_change_required"})
    );
    let blocked = http
        .post(format!("{base}/v2/practice/submissions"))
        .bearer_auth(old.token)
        .json(
            &json!({"problem_id":"p", "revision":"v1", "language":"python3",
                      "source":"print(1)", "request_id":"first-login"}),
        )
        .send()
        .unwrap();
    assert_eq!(blocked.status(), 401);
    let session = login(json!({"id":id, "password":"temporary", "new_password":"personal"}));
    assert_eq!(session.status(), 200);
    let response = session.json::<Value>().unwrap();
    let token = response["token"].as_str().unwrap();
    assert_eq!(store.session_principal(token).unwrap().unwrap().id(), id);
}

#[test]
#[ignore = "requires a dedicated database, running HTTP service and local Python image"]
fn practice_http_to_real_result() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let base = std::env::var("CODENEXUS_TEST_HTTP").unwrap();
    let mut store = Store::connect(&url).unwrap();
    let http = Client::builder().no_proxy().build().unwrap();
    let register = |body: Value| {
        http.post(format!("{base}/v2/students"))
            .json(&body)
            .send()
            .unwrap()
            .status()
    };
    store
        .create_account("protected-teacher", Role::Teacher, "teacher-original")
        .unwrap();
    assert_eq!(
        register(json!({"id":"protected-teacher","password":"different"})),
        409
    );
    assert_eq!(
        store
            .open_session("protected-teacher", "teacher-original")
            .unwrap()
            .principal
            .role(),
        Role::Teacher
    );
    assert_eq!(
        register(json!({"id":"practice-user","password":"test","role":"teacher"})),
        400
    );
    assert_eq!(register(json!({"id":"practice-user","password":""})), 400);
    assert_eq!(
        register(json!({"id":"practice-user","password":"practice-example"})),
        201
    );
    assert_eq!(
        register(json!({"id":"practice-user","password":"different"})),
        409
    );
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
    let guest = |path: &str| http.get(format!("{base}{path}")).send().unwrap();
    assert_eq!(
        guest("/v2/problems?title=%E5%8A%A0&tag=math&difficulty=introductory")
            .json::<Value>()
            .unwrap()["problems"][0]["problem_id"],
        "plus-one"
    );
    assert_eq!(
        guest("/v2/problems?title=%25").json::<Value>().unwrap()["problems"],
        json!([])
    );
    assert_eq!(guest("/v2/problems/plus-one").status(), 200);
    assert_eq!(guest("/v2/problems?progress=unattempted").status(), 401);
    assert_eq!(guest("/v2/problems?progress=unknown").status(), 400);
    assert_eq!(
        guest("/v2/problems?solved=true&progress=solved").status(),
        400
    );
    assert_eq!(
        get("/v2/problems?progress=unattempted")["problems"][0]["problem_id"],
        "plus-one"
    );
    let run_worker = || {
        assert!(Command::new(env!("CARGO_BIN_EXE_codenexus-worker"))
            .arg("--once")
            .env("CODENEXUS_DATABASE_URL", &url)
            .env_remove("CODENEXUS_CPP_IMAGE")
            .status()
            .unwrap()
            .success())
    };
    let mut wrong = input.clone();
    wrong["source"] = json!("print(0)");
    wrong["request_id"] = json!("first-wrong");
    let wrong = post(&wrong)
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .unwrap();
    run_worker();
    assert_eq!(
        get(&format!(
            "/v2/submissions/{}/status",
            wrong["submission_id"].as_str().unwrap()
        ))["result"],
        "wrong_answer"
    );
    assert_eq!(
        get("/v2/problems?progress=unattempted")["problems"],
        json!([])
    );
    assert_eq!(
        get("/v2/problems?progress=attempted")["problems"][0]["problem_id"],
        "plus-one"
    );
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
    run_worker();
    assert_eq!(get(&path)["result"], "accepted");
    let details_path = format!("/v2/submissions/{id}/details");
    let details = get(&details_path);
    assert_eq!(details["verdict"], "accepted");
    assert_eq!(details["cases"][0]["verdict"], "accepted");
    let teacher_session = store
        .open_session("protected-teacher", "teacher-original")
        .unwrap();
    assert_eq!(
        http.get(format!("{base}{details_path}"))
            .bearer_auth(teacher_session.token)
            .send()
            .unwrap()
            .status(),
        404
    );
    assert_eq!(
        http.get(format!("{base}{details_path}"))
            .send()
            .unwrap()
            .status(),
        401
    );
    let history = get("/v2/me/submissions");
    let history = history["entries"].as_array().unwrap();
    assert_eq!(history.len(), 2);
    assert!(history.iter().any(|entry| entry["submission_id"] == id));
    assert!(history
        .iter()
        .any(|entry| entry["submission_id"] == wrong["submission_id"]));
    assert_eq!(get("/v2/me/profile")["public_solved"], 1);
    assert_eq!(
        get("/v2/problems?solved=true")["problems"][0]["problem_id"],
        "plus-one"
    );
    assert_eq!(get("/v2/problems?solved=false")["problems"], json!([]));
    assert_eq!(
        get("/v2/problems?progress=solved")["problems"][0]["problem_id"],
        "plus-one"
    );
    assert_eq!(
        get("/v2/problems?progress=attempted")["problems"],
        json!([])
    );
    assert_eq!(
        get("/v2/me/profile")["solved_by_difficulty"],
        json!({"introductory":1})
    );
    verify_mixed_batch(&mut store, &token, &id);
    let languages = || guest("/v2/judge/languages").json::<Value>().unwrap();
    assert_eq!(languages(), json!({"languages":["python3"]}));
    let mut cpp = input.clone();
    cpp["language"] = json!("cpp");
    cpp["source"] = json!("int main() {}");
    cpp["request_id"] = json!("http-cpp");
    let disabled = post(&cpp);
    assert_eq!(disabled.status(), 422);
    assert_eq!(
        disabled.json::<Value>().unwrap(),
        json!({"error":"language_disabled"})
    );
    store.set_cpp_enabled(true).unwrap();
    assert_eq!(languages(), json!({"languages":["python3","cpp"]}));
    let queued = post(&cpp);
    assert_eq!(queued.status(), 202);
    let receipt = queued.json::<Value>().unwrap();
    store.set_cpp_enabled(false).unwrap();
    let replayed = post(&cpp);
    assert_eq!(replayed.status(), 202);
    assert_eq!(replayed.json::<Value>().unwrap(), receipt);
    store.close_session(&token).unwrap();
    let next_login = login("practice-example").json::<Value>().unwrap();
    let revisited = http
        .get(format!("{base}/v2/problems?progress=solved"))
        .bearer_auth(next_login["token"].as_str().unwrap())
        .send()
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .unwrap();
    assert_eq!(revisited["problems"][0]["problem_id"], "plus-one");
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
    assert!(matches!(
        store
            .submit_public_practice(
                &principal,
                "plus-one",
                "v1",
                &cpp.request_id,
                Language::Cpp,
                &cpp.source
            )
            .unwrap(),
        LanguageDisabled
    ));
    assert!(matches!(
        store
            .submit_practice_batch(&[(token, &cpp)])
            .unwrap()
            .as_slice(),
        [Some(LanguageDisabled)]
    ));
    store.set_cpp_enabled(true).unwrap();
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
    store.set_cpp_enabled(false).unwrap();
    assert!(matches!(
        store.submit_public_practice(&principal, "plus-one", "v1", &cpp.request_id, Language::Cpp, &cpp.source).unwrap(),
        Queued(ref id) if matches!(&results[0], Some(Queued(first)) if first == id)
    ));
    assert!(matches!(
        store.submit_practice_batch(&[(token, &cpp), (token, &missing)]).unwrap().as_slice(),
        [Some(Queued(id)), Some(LanguageDisabled)] if matches!(&results[0], Some(Queued(first)) if first == id)
    ));
    let claim = store.claim_for(Language::Cpp, 30).unwrap().unwrap();
    assert!(matches!(&results[0],Some(Queued(id)) if id==&claim.submission_id));
    assert_eq!(claim.source, cpp.source);
    assert!(store.claim_for(Language::Cpp, 30).unwrap().is_none());
}
