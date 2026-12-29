use codenexus_core::{
    api_keys::ApiScope,
    identity::{LoginError, PasswordChangeRequired, Role},
    runtime::store::{BatchAccountInput, PracticeInput, Registration, Store},
};

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn managed_passwords_cannot_authorize_requests_before_replacement() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    store
        .create_account("operator", Role::Teacher, "fixture-password")
        .unwrap();
    store.set_site_operator("operator", true).unwrap();
    let op = store
        .open_session("operator", "fixture-password")
        .unwrap()
        .principal;
    assert_eq!(
        store.register_student("existing", "own-password").unwrap(),
        Registration::Created
    );
    let report = store
        .batch_import_accounts(
            &op,
            Some("school"),
            &[
                BatchAccountInput {
                    id: "existing".into(),
                    password: None,
                    role: None,
                },
                BatchAccountInput {
                    id: "roster".into(),
                    password: None,
                    role: None,
                },
            ],
        )
        .unwrap();
    assert_eq!(report.skipped_existing, ["existing"]);
    store.open_session("existing", "own-password").unwrap();
    let initial = &report.created[0].initial_password;
    assert!(store
        .open_session("roster", initial)
        .unwrap_err()
        .is::<PasswordChangeRequired>());
    store
        .create_managed_account(&op, "teacher", Role::Teacher, "temporary", false, None)
        .unwrap();
    assert!(store
        .open_session("teacher", "temporary")
        .unwrap_err()
        .is::<PasswordChangeRequired>());
    assert!(store
        .login_session("roster", "wrong", Some("personal"))
        .unwrap_err()
        .is::<LoginError>());
    for invalid in [initial.as_str(), "short", &"x".repeat(1025)] {
        assert!(store
            .login_session("roster", initial, Some(invalid))
            .unwrap_err()
            .is::<PasswordChangeRequired>());
    }
    let session = store
        .login_session("roster", initial, Some("personal"))
        .unwrap();
    assert!(store.open_session("roster", initial).is_err());
    assert!(store
        .login_session("roster", "personal", Some("unexpected"))
        .is_err());
    assert!(store
        .session_still_active(&session.token, "roster")
        .unwrap());
    let scopes = [ApiScope::Read, ApiScope::PracticeWrite];
    let key = store
        .create_api_key(&session.principal, "old", &scopes, None)
        .unwrap();
    store
        .update_managed_account(
            &op,
            "roster",
            None,
            None,
            Some("temporary"),
            None,
            None,
            None,
        )
        .unwrap();
    assert!(!store
        .session_still_active(&session.token, "roster")
        .unwrap());
    assert!(store
        .create_api_key(&session.principal, "late", &scopes, None)
        .is_err());
    assert!(store
        .open_session("roster", "temporary")
        .unwrap_err()
        .is::<PasswordChangeRequired>());
    let input = PracticeInput {
        problem_id: "p".into(),
        revision: "v1".into(),
        request_id: "attempt".into(),
        language: "python3".into(),
        source: "print(1)".into(),
    };
    for token in [&session.token, &key.token] {
        assert!(store.session_principal(token).unwrap().is_none());
        assert!(store.submit_practice_batch(&[(token, &input)]).unwrap()[0].is_none());
    }
    store
        .login_session("roster", "temporary", Some("replacement"))
        .unwrap();
    assert!(store.session_principal(&key.token).unwrap().is_none());
    store.open_session("roster", "replacement").unwrap();
}
