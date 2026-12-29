use codenexus_core::identity::Role;
use codenexus_core::runtime::store::Store;
use postgres::{Client, NoTls};

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn session_lifecycle_survives_reconnect() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let connect = || Store::connect(&url).unwrap();
    let mut store = connect();
    store.init().unwrap();
    store
        .create_account("one", Role::Teacher, "initial-example")
        .unwrap();
    assert!(store
        .create_account("one", Role::Student, "replacement")
        .is_err());
    assert!(store.open_session("one", "wrong").is_err());
    let first = store.open_session("one", "initial-example").unwrap();
    let second = store.open_session("one", "initial-example").unwrap();
    assert_ne!(first.token, second.token);
    drop(store);
    let mut store = connect();
    store.init().unwrap();
    assert_eq!(
        store.session_principal(&first.token).unwrap(),
        Some(first.principal)
    );
    store.close_session(&first.token).unwrap();
    assert!(store.session_principal(&first.token).unwrap().is_none());
    assert!(store.session_principal(&second.token).unwrap().is_some());
    store
        .reset_account_password("one", "changed-example")
        .unwrap();
    assert!(store.session_principal(&second.token).unwrap().is_none());
    assert!(store.open_session("one", "initial-example").is_err());
    assert!(store.open_session("one", "changed-example").is_err());
    let third = store
        .login_session("one", "changed-example", Some("personal-example"))
        .unwrap();
    store.set_account_enabled("one", false).unwrap();
    assert!(store.open_session("one", "personal-example").is_err());
    store.set_account_enabled("one", true).unwrap();
    assert!(store.session_principal(&third.token).unwrap().is_none());
    let last = store.open_session("one", "personal-example").unwrap();
    Client::connect(&url,NoTls).unwrap().execute(
        "UPDATE public.codenexus_v2_sessions SET expires_at=now()-interval '1 second' WHERE account_id='one'", &[]
    ).unwrap();
    assert!(store.session_principal(&last.token).unwrap().is_none());
    assert_eq!(store.purge_expired_sessions().unwrap(), 1);
}
