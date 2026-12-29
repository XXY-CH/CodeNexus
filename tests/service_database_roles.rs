use postgres::{Client, NoTls};

fn setting(name: &str) -> String {
    std::env::var(name)
        .unwrap_or_else(|_| panic!("{name} is required for this ignored integration test"))
}

#[test]
#[ignore = "requires a dedicated migrated database and all four service role URLs"]
fn service_roles_have_runtime_access_and_fail_independently() {
    let admin_url = setting("CODENEXUS_TEST_DATABASE_ADMIN_URL");
    let community_url = setting("CODENEXUS_COMMUNITY_DATABASE_URL");
    let learning_url = setting("CODENEXUS_LEARNING_DATABASE_URL");
    let teaching_url = setting("CODENEXUS_TEACHING_DATABASE_URL");
    let events_url = setting("CODENEXUS_EVENTS_DATABASE_URL");
    let mut admin = Client::connect(&admin_url, NoTls).unwrap();

    for (url, role) in [
        (&community_url, "codenexus_community"),
        (&learning_url, "codenexus_learning"),
        (&teaching_url, "codenexus_teaching"),
        (&events_url, "codenexus_events"),
    ] {
        let mut service = Client::connect(url, NoTls).unwrap();
        let privileges = service
            .query_one(
                "SELECT current_user,
                        has_schema_privilege(current_user, 'public', 'CREATE'),
                        has_table_privilege(current_user, 'public.codenexus_v2_accounts', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_accounts', 'UPDATE'),
                        has_table_privilege(current_user, 'public.codenexus_v2_class_tiers', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_problem_discussions', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_outbox', 'UPDATE'),
                        has_table_privilege(current_user, 'public.codenexus_v2_site_settings', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_content_reports', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_content_reports', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_direct_messages', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_notifications', 'INSERT')",
                &[],
            )
            .unwrap();
        assert_eq!(privileges.get::<_, String>(0), role);
        assert!(!privileges.get::<_, bool>(1));
        assert_eq!(privileges.get::<_, bool>(2), role != "codenexus_events");
        assert!(!privileges.get::<_, bool>(3));
        assert_eq!(privileges.get::<_, bool>(4), role == "codenexus_teaching");
        assert_eq!(privileges.get::<_, bool>(5), role == "codenexus_community");
        assert_eq!(privileges.get::<_, bool>(6), role == "codenexus_events");
        assert!(!privileges.get::<_, bool>(7));
        assert_eq!(privileges.get::<_, bool>(8), role == "codenexus_community");
        assert_eq!(privileges.get::<_, bool>(9), role == "codenexus_community");
        assert_eq!(privileges.get::<_, bool>(10), role == "codenexus_community");
        assert_eq!(
            privileges.get::<_, bool>(11),
            role == "codenexus_community" || role == "codenexus_teaching"
        );
        assert!(service
            .batch_execute("CREATE TABLE public.codenexus_role_ddl_probe (id integer)")
            .is_err());
    }

    let mut community = Client::connect(&community_url, NoTls).unwrap();
    let mut transaction = community.transaction().unwrap();
    transaction
        .execute(
            "INSERT INTO public.codenexus_v2_announcements (title, body, created_by, created_at) VALUES ('role test', 'temporary', 'test', 1)",
            &[],
        )
        .unwrap();
    transaction.rollback().unwrap();

    let mut learning = Client::connect(&learning_url, NoTls).unwrap();
    let mut transaction = learning.transaction().unwrap();
    transaction
        .execute(
            "INSERT INTO public.codenexus_v2_code_templates (account_id, language, name, source) VALUES ('role-test', 'python3', 'temporary', ''::bytea)",
            &[],
        )
        .unwrap();
    transaction.rollback().unwrap();

    let mut teaching = Client::connect(&teaching_url, NoTls).unwrap();
    let mut transaction = teaching.transaction().unwrap();
    transaction
        .execute(
            "INSERT INTO public.codenexus_v2_class_tiers (class_id, learner_id, tier, updated_by) VALUES ('role-test', 'role-test', 'standard', 'role-test')",
            &[],
        )
        .unwrap();
    transaction.rollback().unwrap();

    let mut events = Client::connect(&events_url, NoTls).unwrap();
    let mut transaction = events.transaction().unwrap();
    transaction
        .execute(
            "INSERT INTO public.codenexus_v2_outbox (event_type, submission_id, attempt, payload) VALUES ('role.test', 'role-test', 1, '{}'::jsonb)",
            &[],
        )
        .unwrap();
    transaction.rollback().unwrap();

    admin
        .batch_execute("ALTER ROLE codenexus_community NOLOGIN")
        .unwrap();
    assert!(Client::connect(&community_url, NoTls).is_err());
    assert!(Client::connect(&learning_url, NoTls).is_ok());
    assert!(Client::connect(&teaching_url, NoTls).is_ok());
    assert!(Client::connect(&events_url, NoTls).is_ok());
    admin
        .batch_execute("ALTER ROLE codenexus_community LOGIN")
        .unwrap();
}
