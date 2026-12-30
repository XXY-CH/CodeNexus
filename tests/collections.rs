use codenexus_core::{
    identity::Principal,
    progression::Difficulty,
    runtime::{
        store::{PublicProblem, Registration, Store},
        TestCase,
    },
};
use codenexus_learning::{LearningStore, ProblemShelf};
use postgres::{Client, NoTls};

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn private_collections_track_visible_revisions() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    let mut learning = LearningStore::connect(&url).unwrap();
    let mut sql = Client::connect(&url, NoTls).unwrap();
    let mut student = |id| -> Principal {
        assert_eq!(
            store.register_student(id, "list-test").unwrap(),
            Registration::Created
        );
        store.open_session(id, "list-test").unwrap().principal
    };
    let alice = student("alice");
    let bob = student("bob");
    let publish = |store: &mut Store, id: &str, revision: &str| {
        store
            .publish(
                id,
                revision,
                &[TestCase {
                    input: String::new(),
                    expected: "1".into(),
                }],
            )
            .unwrap();
        store
            .publish_public_problem(PublicProblem {
                problem_id: id,
                revision,
                title: id,
                statement: "Print 1",
                difficulty: Difficulty::Basic,
                tags: &[],
                samples: &[],
            })
            .unwrap();
    };
    for id in ["a", "b", "c"] {
        publish(&mut store, id, "r1");
    }
    let shelf = ProblemShelf::List("weekly");
    let stars = ProblemShelf::Favorites;
    assert!(learning
        .create_problem_list(&alice, "weekly", "练习")
        .unwrap());
    assert!(learning
        .create_problem_list(&alice, "extra", "拓展")
        .unwrap());
    assert!(!learning
        .create_problem_list(&alice, "weekly", "different")
        .unwrap());
    assert!(learning
        .create_problem_list(&bob, "weekly", "另外一份")
        .unwrap());
    assert!(!learning.delete_problem_list(&bob, "extra").unwrap());
    assert!(!learning
        .rename_problem_list(&bob, "extra", "denied")
        .unwrap());
    assert!(learning
        .rename_problem_list(&alice, "weekly", "每周")
        .unwrap());
    let page = learning.my_problem_lists(&alice, None, 1).unwrap();
    assert_eq!(page.lists[0].key, "extra");
    assert_eq!(
        learning
            .my_problem_lists(&alice, page.next.as_deref(), 1)
            .unwrap()
            .lists[0]
            .title,
        "每周"
    );
    assert_eq!(
        learning.my_problem_lists(&bob, None, 5).unwrap().lists[0].title,
        "另外一份"
    );
    for id in ["a", "b", "c", "a"] {
        assert!(learning.save_problem(&alice, shelf, id).unwrap());
    }
    assert!(learning.save_problem(&alice, stars, "a").unwrap());
    assert!(learning.save_problem(&bob, stars, "c").unwrap());
    assert!(!learning
        .save_problem(&bob, ProblemShelf::List("extra"), "a")
        .unwrap());
    assert!(!learning.save_problem(&alice, stars, "private").unwrap());
    assert!(learning
        .saved_problems(&bob, shelf, None, 5)
        .unwrap()
        .problems
        .is_empty());
    assert_eq!(
        learning
            .saved_problems(&alice, stars, None, 5)
            .unwrap()
            .problems
            .len(),
        1
    );
    assert_eq!(
        learning
            .saved_problems(&alice, shelf, None, 10)
            .unwrap()
            .problems
            .len(),
        3
    );
    sql.execute(
        "DELETE FROM public.codenexus_v2_public_catalog WHERE problem_id='a'",
        &[],
    )
    .unwrap();
    assert!(!learning.save_problem(&alice, shelf, "a").unwrap());
    assert!(learning
        .saved_problems(&alice, stars, None, 5)
        .unwrap()
        .problems
        .is_empty());
    publish(&mut store, "b", "r2");
    let page = learning.saved_problems(&alice, shelf, None, 1).unwrap();
    assert_eq!(
        (&page.problems[0].problem_id, &page.problems[0].revision),
        (&"b".into(), &"r2".into())
    );
    assert_eq!(
        learning
            .saved_problems(&alice, shelf, page.next.as_deref(), 1)
            .unwrap()
            .problems[0]
            .problem_id,
        "c"
    );
    for _ in 0..2 {
        learning.remove_saved_problem(&alice, shelf, "c").unwrap();
    }
    assert_eq!(
        learning
            .saved_problems(&bob, stars, None, 5)
            .unwrap()
            .problems[0]
            .problem_id,
        "c"
    );
    assert!(learning.delete_problem_list(&alice, "weekly").unwrap());
    assert!(learning
        .create_problem_list(&alice, "weekly", "新题单")
        .unwrap());
    assert!(learning
        .saved_problems(&alice, shelf, None, 5)
        .unwrap()
        .problems
        .is_empty());
}
