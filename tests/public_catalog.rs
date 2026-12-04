use codenexus_core::{
    ide::PublicSample,
    progression::Difficulty,
    runtime::{
        store::{CatalogFilter, PublicProblem, Store},
        TestCase,
    },
};

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn public_catalog_publication() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    let case = TestCase {
        input: "private-input".into(),
        expected: "private-output".into(),
    };
    store.publish("catalog-1", "r1", &[case]).unwrap();
    assert!(store.public_problem("catalog-1").unwrap().is_none());
    let samples = [PublicSample::new("demo".into(), "1".into(), "2".into()).unwrap()];
    let definition = |revision| PublicProblem {
        problem_id: "catalog-1",
        revision,
        title: "递增",
        statement: "输出输入值加一。",
        difficulty: Difficulty::Basic,
        tags: &["数学"],
        samples: &samples,
    };
    store.publish_public_problem(definition("r1")).unwrap();
    assert!(store.publish_public_problem(definition("missing")).is_err());
    let detail = store.public_problem("catalog-1").unwrap().unwrap();
    assert_eq!(detail.entry.revision, "r1");
    let serialized = serde_json::to_string(&detail).unwrap();
    assert!(!serialized.contains("private-"));
    assert_eq!(detail.samples[0]["input"], "1");
    store
        .create_account(
            "catalog-reader",
            codenexus_core::identity::Role::Student,
            "catalog-test",
        )
        .unwrap();
    let viewer = store
        .open_session("catalog-reader", "catalog-test")
        .unwrap()
        .principal;
    let filter = CatalogFilter {
        tag: Some("数学".into()),
        difficulty: Some(Difficulty::Basic),
        ..Default::default()
    };
    assert_eq!(
        store
            .public_catalog(&viewer, &filter, 1)
            .unwrap()
            .problems
            .len(),
        1
    );
}
