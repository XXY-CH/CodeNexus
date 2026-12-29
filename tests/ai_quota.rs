use std::sync::Barrier;

use codenexus_core::{identity::Role, runtime::store::Store};
use postgres::{Client, NoTls};

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn daily_quota_is_atomic_persistent_and_scoped_to_account_and_utc_day() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    for id in ["quota-a", "quota-b"] {
        store
            .create_account(id, Role::Teacher, "sample quota password")
            .unwrap();
    }
    let mut db = Client::connect(&url, NoTls).unwrap();
    db.execute(
        "INSERT INTO public.codenexus_v2_ai_quota (account_id, day_utc, request_count)
         VALUES ('quota-a', (now() AT TIME ZONE 'UTC')::date - 1, 17)",
        &[],
    )
    .unwrap();
    assert!(!store.reserve_ai_request("quota-a", 0).unwrap());
    let peers: Vec<_> = (0..8)
        .map(|_| Store::connect_for_reads(&url).unwrap())
        .collect();
    let start = Barrier::new(peers.len());
    let admitted = std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        for mut peer in peers {
            let start = &start;
            jobs.push(scope.spawn(move || {
                start.wait();
                peer.reserve_ai_request("quota-a", 3).unwrap()
            }));
        }
        jobs.into_iter()
            .map(|job| usize::from(job.join().unwrap()))
            .sum::<usize>()
    });
    assert_eq!(admitted, 3);
    let mut fresh = Store::connect(&url).unwrap();
    assert!(!fresh.reserve_ai_request("quota-a", 3).unwrap());
    assert!(!fresh.reserve_ai_request("quota-a", 2).unwrap());
    assert!(fresh.reserve_ai_request("quota-a", 4).unwrap());
    assert!(fresh.reserve_ai_request("quota-b", 1).unwrap());
    assert!(!fresh.reserve_ai_request("quota-b", 1).unwrap());
    let counts: Vec<i64> = db
        .query(
            "SELECT request_count FROM public.codenexus_v2_ai_quota ORDER BY account_id, day_utc",
            &[],
        )
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(counts, [17, 4, 1]);
}
